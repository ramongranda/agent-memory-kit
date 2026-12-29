use crate::{
    backend::Session,
    maintenance::{self as m, checked, field, tool},
    record,
    revisions::{sensitive, Source},
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, IsTerminal, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
use unicode_casefold::UnicodeCaseFold;
fn folder(src: &Source) -> Result<PathBuf> {
    let realm = format!(
        "{:x}",
        Sha256::digest(src.vault.as_os_str().as_encoded_bytes())
    );
    let path = checked(&src.state, &format!("publication/{realm}"))?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&path)?;
    Ok(path)
}
fn public(src: &Source, slug: &str) -> Result<String> {
    ensure!(
        regex::Regex::new(r"^[a-z0-9][a-z0-9-]{0,62}\z")?.is_match(slug),
        "invalid slug"
    );
    let name = format!("Global/Reviewed/{slug}.md");
    checked(&src.vault, &name)?;
    Ok(name)
}
fn read(p: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
fn save(path: &Path, v: &Value) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    serde_json::to_writer(&mut tmp, v)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(path)?;
    Ok(())
}
fn fingerprint(p: &Path) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(fs::read(p)?)))
}
fn drafts(src: &Source) -> Result<PathBuf> {
    let dir = folder(src)?;
    for entry in fs::read_dir(&dir)? {
        let e = entry?;
        if e.file_type()?.is_file()
            && e.file_name()
                .to_str()
                .is_some_and(|s| s.starts_with("draft-") && s.ends_with(".pending"))
            && e.metadata()?
                .modified()?
                .elapsed()
                .is_ok_and(|t| t > Duration::from_secs(86400))
        {
            fs::remove_file(e.path())?
        }
    }
    Ok(dir)
}
async fn stage(s: &Session, p: &Value, repo: &Path, args: &Value) -> Result<Value> {
    let src = m::scope(p)?;
    let other = crate::binding::profile(&repo.join(field(args, "other_repo")?))?;
    let second = m::scope(&other)?;
    ensure!(
        src.scope != second.scope && src.vault == second.vault && p["project"] == other["project"],
        "distinct bindings to same vault required"
    );
    let keys = m::strings(&args["keys"])?;
    let summary = field(args, "summary")?;
    let slug = field(args, "slug")?;
    let id = public(&src, slug)?;
    ensure!(
        keys.len() == 2
            && (8..=400).contains(&summary.chars().count())
            && !sensitive(summary)
            && !summary.contains(['\n', '\r', '/', '\\', '`', '<', '>', '[', ']']),
        "invalid publication summary"
    );
    let text = format!("{slug} {summary}").case_fold().collect::<String>();
    let mut sources = vec![];
    let mut unique = BTreeSet::new();
    let _guard = record::writer(&src).await?;
    for (profile, key) in [p, &other].into_iter().zip(keys) {
        let source = Source::new(profile, &json!({"key":key}))?;
        let (rows, checksum) = source.load(s).await?;
        ensure!(
            rows.len() == 1 && !checksum.is_null(),
            "stable evidence required"
        );
        let row = &rows[0];
        let stamp = chrono::Utc::now().to_rfc3339();
        ensure!(
            record::resolve(&rows, &source, &stamp, &stamp)?["revision"] == row["id"]
                && row["kind"] == "decision"
                && row["anchors"].as_object().is_none_or(|a| a.is_empty())
                && row["valid_to"].is_null(),
            "stable evidence required"
        );
        let primary = field(row, "source")?;
        ensure!(
            unique.insert(primary.to_string())
                && [&source.scope, primary, &key]
                    .iter()
                    .all(|v| !text.contains(&v.case_fold().collect::<String>())),
            "independent private evidence required"
        );
        sources.push(json!({"path":source.identifier,"hash":fingerprint(&checked(&src.vault,&source.identifier)?)?,"marker":source.marker.file_name().unwrap().to_str().unwrap().trim_start_matches("forgotten-")}));
    }
    let draft = uuid::Uuid::new_v4().to_string();
    save(
        &drafts(&src)?.join(format!("draft-{draft}.pending")),
        &json!({"path":id,"summary":summary,"sources":sources}),
    )?;
    Ok(json!({"status":"pending","id":draft,"path":id,"summary":summary}))
}
async fn publish(s: &Session, p: &Value, args: &Value) -> Result<Value> {
    let src = m::scope(p)?;
    let uuid = uuid::Uuid::parse_str(field(args, "draft")?)?;
    let dir = drafts(&src)?;
    let path = checked(&dir, &format!("draft-{uuid}.pending"))?;
    let data = read(&path)?;
    let id = field(&data, "path")?;
    let slug = Path::new(id)
        .file_stem()
        .and_then(|v| v.to_str())
        .context("invalid publication path")?;
    ensure!(
        public(&src, slug)? == id && io::stdin().is_terminal(),
        "interactive review required"
    );
    let summary = field(&data, "summary")?;
    println!("{id}\n{summary}");
    print!("Type the publication path to confirm: ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if answer.trim_end_matches(['\r', '\n']) != id {
        return Ok(json!({"status":"cancelled"}));
    }
    let _guard = record::writer(&src).await?;
    if read(&path)? != data {
        return Ok(json!({"status":"stale"}));
    }
    for entry in data["sources"].as_array().context("missing sources")? {
        let file = checked(&src.vault, field(entry, "path")?)?;
        if !file.is_file()
            || checked(
                &src.state,
                &format!("forgotten-{}", field(entry, "marker")?),
            )?
            .exists()
            || fingerprint(&file)? != entry["hash"]
        {
            return Ok(json!({"status":"stale"}));
        }
    }
    let manifest = checked(&dir, &format!("{slug}.json"))?;
    if checked(&src.vault, id)?.exists() || manifest.exists() && read(&manifest)? != data {
        return Ok(json!({"status":"conflict"}));
    }
    if !manifest.exists() {
        save(&manifest, &data)?
    }
    tool(
        s,
        "bm_write",
        json!({"identifier":id,"content":format!("# {slug}\n\n{summary}\n"),"overwrite":false}),
    )
    .await?;
    fs::remove_file(path)?;
    Ok(json!({"status":"published","path":id}))
}
async fn forget(s: &Session, p: &Value, args: &Value) -> Result<Value> {
    let src = Source::new(p, args)?;
    let _guard = record::writer(&src).await?;
    let id = &src.identifier;
    if !checked(&src.vault, id)?.is_file() {
        return Ok(json!({"status":if src.marker.exists(){"deleted"}else{"empty"}}));
    }
    let note = tool(s, "bm_read", json!({"identifier":id})).await?;
    let checksum = field(&note, "checksum")?;
    if args["checksum"] != checksum {
        return Ok(json!({"status":"stale","checksum":checksum}));
    }
    let mut deps = vec![];
    let mut manifests = vec![];
    let root = format!("Projects/{}/Recipes", src.scope);
    let recipes = checked(&src.vault, &root)?;
    if recipes.is_dir() {
        for entry in fs::read_dir(recipes)? {
            let name = entry?.file_name();
            let Some(name) = name.to_str().filter(|n| n.ends_with(".md")) else {
                continue;
            };
            let path = format!("{root}/{name}");
            checked(&src.vault, &path)?;
            let recipe = tool(s, "bm_read", json!({"identifier":path})).await?;
            if field(&recipe, "content")?.contains("<!-- amk:recipe -->")
                && m::manifest(&recipe)?["evidence"]
                    .as_array()
                    .context("invalid recipe evidence")?
                    .iter()
                    .any(|e| e["key"] == src.key)
            {
                deps.push((path, field(&recipe, "checksum")?.to_owned()));
            }
        }
    }
    let count = deps.len();
    for entry in fs::read_dir(folder(&src)?)? {
        let entry = entry?;
        let file = entry.path();
        if !matches!(
            file.extension().and_then(|e| e.to_str()),
            Some("json" | "pending")
        ) {
            continue;
        }
        ensure!(entry.file_type()?.is_file(), "unsafe manifest");
        let data = read(&file)?;
        if data["sources"]
            .as_array()
            .context("missing sources")?
            .iter()
            .any(|e| e["path"] == *id)
        {
            if file.extension().is_some_and(|e| e == "json") {
                let path = field(&data, "path")?;
                let slug = Path::new(path)
                    .file_stem()
                    .and_then(|v| v.to_str())
                    .context("missing slug")?;
                ensure!(public(&src, slug)? == path, "invalid publication path");
                if checked(&src.vault, path)?.is_file() {
                    let v = tool(s, "bm_read", json!({"identifier":path})).await?;
                    deps.push((path.into(), field(&v, "checksum")?.into()));
                }
            }
            manifests.push(file);
        }
    }
    if args["apply"] != true {
        return Ok(
            json!({"status":"preview","revisions":crate::revisions::BLOCK.find_iter(field(&note,"content")?).count(),"dependent_recipes":count,"dependent_publications":manifests.len(),"checksum":checksum}),
        );
    }
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&src.marker)?;
    for (name, version) in deps {
        tool(
            s,
            "bm_delete",
            json!({"identifier":name,"expected_checksum":version}),
        )
        .await?;
    }
    for file in manifests {
        fs::remove_file(file)?
    }
    tool(
        s,
        "bm_delete",
        json!({"identifier":id,"expected_checksum":checksum}),
    )
    .await?;
    Ok(json!({"status":"deleted"}))
}
pub async fn run(s: &Session, p: &Value, repo: &Path, action: &str, args: &Value) -> Result<Value> {
    match action {
        "stage-global" => stage(s, p, repo, args).await,
        "publish-global" => publish(s, p, args).await,
        _ => forget(s, p, args).await,
    }
}
