//! Portable vault snapshots. Only Markdown and explicitly recognized AMK state cross machines.
use crate::{
    backend, binding,
    maintenance::{checked, scope},
    record,
    revisions::{self, Source},
};
use anyhow::{bail, ensure, Context, Result};
use clap::Parser;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

#[derive(Parser)]
#[command(
    name = "amk backup",
    about = "Save the bound local project's Markdown and deletion markers"
)]
struct Backup {
    archive: PathBuf,
}
#[derive(Parser)]
#[command(
    name = "amk restore",
    about = "Verify a backup and preview conflicts before restoring"
)]
struct Restore {
    archive: PathBuf,
    #[arg(long)]
    apply: bool,
    #[arg(long)]
    project: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    project: String,
    scope: Uuid,
    notes: BTreeMap<String, String>,
    forgotten: BTreeSet<String>,
    publications: BTreeMap<String, Publication>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Publication {
    path: String,
    summary: String,
    sources: Vec<Evidence>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    path: String,
    hash: String,
    marker: String,
}
fn hash(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn decision(path: &str) -> Option<(&str, &str)> {
    let mut parts = path.strip_prefix("Projects/")?.split('/');
    let scope = parts.next()?;
    Uuid::parse_str(scope).ok()?;
    let key = parts.next()?.strip_suffix(".md")?;
    (parts.next().is_none() && revisions::KEY.is_match(key)).then_some((scope, key))
}
fn marker(scope: &str, key: &str) -> String {
    hash(format!("{scope}/{key}"))
}
fn name_ok(path: &str) -> bool {
    path.ends_with(".md")
        && path.split('/').all(|c| {
            !c.is_empty()
                && !c.starts_with('.')
                && !c.contains('\\')
                && !c.chars().any(char::is_control)
        })
}
fn publication_dir(src: &Source) -> Result<PathBuf> {
    checked(
        &src.state,
        &format!(
            "publication/{}",
            hash(src.vault.as_os_str().as_encoded_bytes())
        ),
    )
}
fn markers(src: &Source) -> Result<BTreeSet<String>> {
    let mut result = BTreeSet::new();
    if src.state.try_exists()? {
        for entry in fs::read_dir(&src.state)? {
            let entry = entry?;
            let name = entry.file_name();
            if let Some(id) = name.to_str().and_then(|n| n.strip_prefix("forgotten-")) {
                ensure!(
                    digest(id) && entry.file_type()?.is_file() && entry.metadata()?.len() == 0,
                    "invalid deletion marker"
                );
                result.insert(id.to_owned());
            }
        }
    }
    Ok(result)
}
fn visit(dir: &Path, root: &Path, f: &mut impl FnMut(&str, &Path) -> Result<()>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            visit(&path, root, f)?;
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "md") {
            let name = path
                .strip_prefix(root)?
                .to_str()
                .context("non-UTF8 note path")?;
            ensure!(name_ok(name), "unsupported note path: {name}");
            f(name, &path)?;
        }
    }
    Ok(())
}
impl Publication {
    fn validate(&self, name: &str) -> Result<()> {
        let slug = name
            .strip_suffix(".json")
            .context("invalid publication manifest")?;
        ensure!(
            !slug.is_empty()
                && slug.len() <= 63
                && slug
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && self.path == format!("Global/Reviewed/{slug}.md"),
            "invalid publication path"
        );
        ensure!(
            self.sources.len() == 2 && !revisions::sensitive(&self.summary),
            "invalid publication evidence"
        );
        for e in &self.sources {
            let (scope, key) = decision(&e.path).context("invalid publication source")?;
            ensure!(
                digest(&e.hash) && e.marker == marker(scope, key),
                "invalid evidence marker"
            );
        }
        Ok(())
    }
}
impl Snapshot {
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.project.is_empty() && self.forgotten.iter().all(|s| digest(s)),
            "invalid project or deletion marker"
        );
        for (name, body) in &self.notes {
            ensure!(name_ok(name), "invalid note path");
            ensure!(
                !revisions::sensitive(body),
                "credential-like content in {name}"
            );
            for parent in Path::new(name).ancestors().skip(1) {
                ensure!(
                    !self.notes.contains_key(parent.to_str().unwrap()),
                    "file/directory collision in archive"
                );
            }
        }
        for (name, p) in &self.publications {
            p.validate(name)?;
        }
        Ok(())
    }
    fn read(path: &Path) -> Result<Self> {
        let bytes = fs::read(path)?;
        let split = bytes
            .iter()
            .position(|&b| b == b'\n')
            .context("missing archive header")?;
        let body = &bytes[split + 1..];
        ensure!(
            bytes[..split] == *format!("AMK-BACKUP-1 {}", hash(body)).as_bytes(),
            "unsupported archive or checksum mismatch"
        );
        let archive: Self = serde_json::from_slice(body)?;
        archive.validate()?;
        Ok(archive)
    }
}
fn local(profile: &Value) -> Result<Source> {
    let src = scope(profile)?;
    let listing = Command::new(profile["backend"].as_str().context("missing backend")?)
        .args(["project", "list", "--local", "--json"])
        .output()?;
    ensure!(listing.status.success(), "cannot list local projects");
    backend::verify_listing(
        &serde_json::from_slice(&listing.stdout)?,
        profile["project"].as_str().context("missing project")?,
        &src.vault,
    )?;
    Ok(src)
}
fn guard(src: &Source) -> Result<fs::File> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(record::writer(src))
}
fn suppressed(
    path: &str,
    body: &str,
    pubs: &BTreeMap<String, Publication>,
    markers: &BTreeSet<String>,
) -> Result<bool> {
    if let Some((scope, key)) = decision(path) {
        return Ok(markers.contains(&marker(scope, key)));
    }
    if let Some(slug) = path
        .strip_prefix("Global/Reviewed/")
        .and_then(|s| s.strip_suffix(".md"))
    {
        if let Some(p) = pubs.get(&format!("{slug}.json")) {
            return Ok(p.sources.iter().any(|e| markers.contains(&e.marker)));
        }
    }
    if let Some((scope, _)) = path
        .strip_prefix("Projects/")
        .and_then(|s| s.split_once("/Recipes/"))
    {
        if body.contains("<!-- amk:recipe -->") {
            let manifest = crate::maintenance::manifest(&json!({"content":body}))?;
            return Ok(manifest["evidence"]
                .as_array()
                .context("bad recipe evidence")?
                .iter()
                .filter_map(|e| e["key"].as_str())
                .any(|key| markers.contains(&marker(scope, key))));
        }
    }
    Ok(false)
}
fn publications(src: &Source) -> Result<BTreeMap<String, Publication>> {
    let mut pubs = BTreeMap::new();
    let dir = publication_dir(src)?;
    if dir.try_exists()? {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if entry.path().extension().is_some_and(|s| s == "json") {
                ensure!(entry.file_type()?.is_file(), "unsafe publication manifest");
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("invalid manifest filename"))?;
                let p: Publication = serde_json::from_slice(&fs::read(entry.path())?)?;
                p.validate(&name)?;
                pubs.insert(name, p);
            }
        }
    }
    Ok(pubs)
}
fn create(repo: &Path, path: &Path) -> Result<Value> {
    let profile = binding::profile(repo)?;
    let src = local(&profile)?;
    let _guard = guard(&src)?;
    let mut snapshot = Snapshot {
        project: profile["project"].as_str().unwrap().into(),
        scope: Uuid::parse_str(&src.scope)?,
        forgotten: markers(&src)?,
        notes: BTreeMap::new(),
        publications: publications(&src)?,
    };
    visit(&src.vault, &src.vault, &mut |name, file| {
        let body = fs::read_to_string(file)?;
        if !suppressed(name, &body, &snapshot.publications, &snapshot.forgotten)? {
            snapshot.notes.insert(name.into(), body);
        }
        Ok(())
    })?;
    snapshot
        .publications
        .retain(|_, p| snapshot.notes.contains_key(&p.path));
    snapshot.validate()?;
    let body = serde_json::to_vec(&snapshot)?;
    let checksum = hash(&body);
    let path = std::path::absolute(path)?;
    let parent = path
        .parent()
        .context("invalid archive path")?
        .canonicalize()?;
    ensure!(
        !parent.starts_with(&src.vault),
        "save the archive outside the vault"
    );
    let mut temp = tempfile::NamedTempFile::new_in(&parent)?;
    writeln!(temp, "AMK-BACKUP-1 {checksum}")?;
    temp.write_all(&body)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(&path)?;
    Ok(
        json!({"status":"created","archive":path,"checksum":checksum,"notes":snapshot.notes.len(),"scope":snapshot.scope,"project":snapshot.project,"markers":snapshot.forgotten.len()}),
    )
}

// Basic Memory 1.1.0 keeps both the input and final hashes when indexing rewrites
// frontmatter. If the local index cannot attest to both byte strings, keep the conflict.
fn rewrite_index() -> Option<rusqlite::Connection> {
    let dir = std::env::var_os("BASIC_MEMORY_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_CONFIG_HOME").map(|p| PathBuf::from(p).join("basic-memory"))
        })
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".basic-memory")))?;
    rusqlite::Connection::open_with_flags(
        dir.join("memory.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok()
}

fn indexed_rewrite(
    db: &rusqlite::Connection,
    vault: &Path,
    name: &str,
    before: &[u8],
    after: &[u8],
) -> bool {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM entity e JOIN project p ON e.project_id=p.id
        WHERE p.path=?1 AND e.file_path=?2 AND e.sync_checksum=?3 AND e.checksum=?4)",
        rusqlite::params![vault.to_str(), name, hash(before), hash(after)],
        |row| row.get(0),
    )
    .unwrap_or(false)
}

#[derive(Default)]
struct Plan {
    files: Vec<(PathBuf, Vec<u8>)>,
    conflicts: BTreeSet<String>,
    unchanged: usize,
    suppressed: usize,
}
impl Plan {
    fn consider(
        &mut self,
        root: &Path,
        name: &str,
        body: Vec<u8>,
        json_manifest: bool,
        index: Option<&rusqlite::Connection>,
    ) -> Result<()> {
        let path = match checked(root, name) {
            Ok(p) => p,
            Err(_) => {
                self.conflicts.insert(name.into());
                return Ok(());
            }
        };
        match fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() => {
                let existing = fs::read(&path)?;
                let equal = if json_manifest {
                    serde_json::from_slice::<Value>(&existing).ok()
                        == Some(serde_json::from_slice(&body)?)
                } else {
                    existing == body
                        || index.is_some_and(|db| indexed_rewrite(db, root, name, &body, &existing))
                };
                if equal {
                    self.unchanged += 1
                } else {
                    self.conflicts.insert(name.into());
                }
            }
            Ok(_) => {
                self.conflicts.insert(name.into());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self.files.push((path, body)),
            Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => {
                self.conflicts.insert(name.into());
            }
            Err(e) => return Err(e.into()),
        }
        Ok(())
    }
}
fn plan(src: &Source, archive: &Snapshot) -> Result<Plan> {
    let mut plan = Plan::default();
    let mut forgotten = markers(src)?;
    forgotten.extend(archive.forgotten.iter().cloned());
    for id in &archive.forgotten {
        plan.consider(&src.state, &format!("forgotten-{id}"), vec![], false, None)?;
    }
    let dir = publication_dir(src)?;
    for (name, p) in &archive.publications {
        if !p.sources.iter().any(|e| forgotten.contains(&e.marker)) {
            plan.consider(&dir, name, serde_json::to_vec(p)?, true, None)?;
        }
    }
    let mut derived = publications(src)?;
    for (name, p) in &archive.publications {
        derived.entry(name.clone()).or_insert_with(|| p.clone());
    }
    visit(&src.vault, &src.vault, &mut |name, path| {
        if suppressed(name, &fs::read_to_string(path)?, &derived, &forgotten)? {
            plan.conflicts.insert(name.into());
        }
        Ok(())
    })?;
    let index = rewrite_index();
    for (name, body) in &archive.notes {
        if suppressed(name, body, &derived, &forgotten)? {
            plan.suppressed += 1;
        } else {
            plan.consider(
                &src.vault,
                name,
                body.as_bytes().to_vec(),
                false,
                index.as_ref(),
            )?;
        }
    }
    Ok(plan)
}
fn restore(repo: &Path, runtime: &Path, opts: Restore) -> Result<Value> {
    let archive = Snapshot::read(&opts.archive)?;
    let project = opts.project.as_deref().unwrap_or(&archive.project);
    let (path, prepared) = binding::restore_binding(repo, runtime, project, archive.scope)?;
    let destination = || -> Result<Value> {
        if path.try_exists()? {
            let current = binding::profile(repo)?;
            ensure!(
                current["scope"] == archive.scope.to_string()
                    && current["project"] == project
                    && current["vault"] == prepared["vault"],
                "destination repository has a different binding"
            );
            Ok(current)
        } else {
            Ok(prepared.clone())
        }
    };
    let profile = destination()?;
    let src = local(&profile)?;
    let _guard = if opts.apply { Some(guard(&src)?) } else { None };
    let plan = plan(&src, &archive)?;
    let mut result = json!({"status":"preview","project":project,"scope":archive.scope,"new_files":plan.files.len(),"unchanged":plan.unchanged,"suppressed":plan.suppressed,"conflicts":plan.conflicts});
    if !plan.conflicts.is_empty() {
        result["status"] = json!("conflict");
        if opts.apply {
            bail!("{result}");
        }
        return Ok(result);
    }
    if !opts.apply {
        return Ok(result);
    }
    if !path.try_exists()? {
        binding::save(&path, &prepared)?;
    }
    destination()?;
    for (file, body) in plan.files {
        let parent = file.parent().context("invalid destination")?;
        fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        tmp.write_all(&body)?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(file)?;
    }
    let status = Command::new(profile["backend"].as_str().unwrap())
        .args(["reindex", "--search", "--project", project])
        .stdout(std::process::Stdio::null())
        .status()?;
    ensure!(
        status.success(),
        "files restored; rerun restore --apply to retry indexing"
    );
    result["status"] = json!("restored");
    Ok(result)
}
pub fn run(repo: &Path, runtime: &Path, action: &str, args: &[String]) -> Result<Value> {
    let args = std::iter::once(action.to_owned()).chain(args.iter().cloned());
    if action == "backup" {
        create(repo, &Backup::parse_from(args).archive)
    } else {
        restore(repo, runtime, Restore::parse_from(args))
    }
}
