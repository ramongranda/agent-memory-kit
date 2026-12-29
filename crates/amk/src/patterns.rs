use crate::{
    backend::Session,
    maintenance::{self as m, field},
    record,
    revisions::{Source, KEY},
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    os::unix::fs::DirBuilderExt,
    path::Path,
};
use unicode_casefold::UnicodeCaseFold;
type Signature = (String, Vec<String>);
fn signature(flow: &Value) -> Result<Signature> {
    record::validate_workflow(flow)?;
    Ok((field(flow, "context")?.into(), m::strings(&flow["steps"])?))
}
fn shorter(sig: &Signature) -> BTreeSet<Signature> {
    let mut out = BTreeSet::new();
    if sig.1.len() > 2 {
        for (i, step) in sig.1.iter().enumerate() {
            if matches!(step.as_str(), "inspect" | "check-status") {
                let mut steps = sig.1.clone();
                steps.remove(i);
                out.insert((sig.0.clone(), steps));
            }
        }
    }
    out
}
fn hash(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn token(v: &Value) -> String {
    // Existing review pins hash JSON using Python's default separators; identity fields are ASCII.
    fn format(v: &Value) -> String {
        match v {
            Value::Array(a) => format!("[{}]", a.iter().map(format).collect::<Vec<_>>().join(", ")),
            Value::Object(o) => format!(
                "{{{}}}",
                o.iter()
                    .map(|(k, v)| format!("{}: {}", json!(k), format(v)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            _ => v.to_string(),
        }
    }
    hash(format(v))
}
fn owners(repo: &Path, context: &str) -> Result<BTreeMap<String, String>> {
    let base = repo.join("skills");
    let mut out = BTreeMap::new();
    if base.is_symlink() || !base.is_dir() {
        return Ok(out);
    }
    let re = regex::Regex::new(r"^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$")?;
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path().join("SKILL.md");
        if !entry.file_type()?.is_dir()
            || !re.is_match(&name)
            || path.is_symlink()
            || !path.is_file()
            || path.metadata()?.len() > 65536
        {
            continue;
        }
        let data = fs::read(path)?;
        let text = String::from_utf8_lossy(&data);
        let mut lines = text.lines();
        if lines.next() != Some("---") || lines.next() != Some(&format!("name: {name}")) {
            continue;
        }
        if lines
            .filter_map(|l| l.strip_prefix("<!-- amk-context: ")?.strip_suffix(" -->"))
            .any(|s| {
                s == context
                    || s.strip_suffix('*')
                        .is_some_and(|p| !p.is_empty() && context.starts_with(p))
            })
        {
            out.insert(name, hash(&data));
        }
    }
    Ok(out)
}
fn fold(s: &str) -> String {
    s.trim().case_fold().collect()
}
fn group(
    scope: &str,
    entries: &[(Value, Value)],
    mut blocked: BTreeSet<Signature>,
    repo: &Path,
) -> Result<Vec<Value>> {
    let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for entry in entries {
        let sig = signature(&entry.0["workflow"])?;
        if entry.0["workflow"]["outcome"] == "failed" {
            blocked.insert(sig);
        } else {
            groups.entry(sig).or_default().push(entry);
        }
    }
    let mut pairs = BTreeSet::new();
    for sig in groups.keys() {
        for base in shorter(sig) {
            if groups.contains_key(&base) {
                pairs.insert((base, Some(sig.clone())));
            }
        }
    }
    let mut out = vec![];
    for (sig, variant) in groups.keys().cloned().map(|s| (s, None)).chain(pairs) {
        if blocked.contains(&sig)
            || variant.as_ref().is_some_and(|v| {
                blocked.contains(v)
                    || blocked
                        .iter()
                        .any(|b| shorter(b).contains(&sig) || shorter(v).contains(b))
            })
        {
            continue;
        }
        let mut rows = groups[&sig].clone();
        if let Some(v) = &variant {
            rows.extend(&groups[v]);
        }
        rows.sort_by_key(|e| e.0["key"].as_str());
        let (mut sources, mut ops, mut seen, mut evidence) =
            (BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), vec![]);
        for (row, checksum) in rows {
            let source = fold(field(row, "source")?);
            let op = field(row, "id")?;
            if sources.contains(&source) || ops.contains(op) {
                continue;
            }
            sources.insert(source);
            ops.insert(op);
            seen.insert(signature(&row["workflow"])?);
            evidence.push(json!([row["key"], op, checksum]));
        }
        if evidence.len() < 3 || variant.is_some() && seen.len() != 2 {
            continue;
        }
        let matched = owners(repo, &sig.0)?;
        let mut identity = vec![json!(scope), json!(sig)];
        if variant.is_some() || !matched.is_empty() {
            identity.extend([json!(variant), json!(matched)]);
        }
        let name = format!("amk-pattern-{}", &token(&json!(identity))[..16]);
        identity.push(json!(evidence));
        out.push(json!({"name":name,"context":sig.0,"steps":sig.1,"variant":variant.map(|v|v.1),"review_existing":matched.keys().collect::<Vec<_>>(),"support":evidence.len(),"keys":evidence.iter().map(|e|&e[0]).collect::<Vec<_>>(),"pin":token(&json!(identity))}));
    }
    Ok(out)
}
pub async fn scan(
    s: &Session,
    p: &Value,
    repo: &Path,
    trigger: Option<(&str, &str)>,
) -> Result<Vec<Value>> {
    let src = m::scope(p)?;
    let root = format!("Projects/{}", src.scope);
    let now = chrono::Utc::now().to_rfc3339();
    let mut blocked = BTreeSet::new();
    let mut entries = vec![];
    for id in m::files(p, &src)? {
        let path = Path::new(&id);
        let key = path.file_stem().and_then(|v| v.to_str()).unwrap_or("");
        if path.parent() != Some(Path::new(&root)) || !KEY.is_match(key) {
            continue;
        }
        let body = fs::read_to_string(m::checked(&src.vault, &id)?)?;
        if !body.contains("\"workflow\"") || !body.contains("<!-- amk:revision -->") {
            continue;
        }
        let source = Source::new(p, &json!({"key":key}))?;
        let (rows, checksum) = source.load(s).await?;
        let state = record::resolve(&rows, &source, &now, &now)?;
        for row in rows {
            if row.get("workflow").is_none() {
                continue;
            }
            let sig = signature(&row["workflow"])?;
            if state["status"] == "conflict"
                && state["revisions"]
                    .as_array()
                    .is_some_and(|a| a.contains(&row["id"]))
            {
                blocked.insert(sig);
                continue;
            }
            if state["status"] != "ok" || state["revision"] != row["id"] {
                continue;
            }
            if row["kind"] != "observation"
                || !row["anchors"]
                    .as_object()
                    .is_some_and(|a| !a.is_empty() && a.values().all(Value::is_string))
                || !m::anchored(repo, &row)?
            {
                blocked.insert(sig);
            } else {
                entries.push((row, checksum.clone()));
            }
        }
    }
    if let Some((key, id)) = trigger {
        let Some((row, _)) = entries
            .iter()
            .find(|(r, _)| r["key"] == key && r["id"] == id)
        else {
            return Ok(vec![]);
        };
        if entries.iter().any(|(r, _)| {
            r["key"] != key
                && r["workflow"] == row["workflow"]
                && (r["id"] == id
                    || fold(r["source"].as_str().unwrap_or(""))
                        == fold(row["source"].as_str().unwrap_or("")))
        }) {
            return Ok(vec![]);
        }
    }
    group(&src.scope, &entries, blocked, repo)
}
pub async fn run(s: &Session, p: &Value, repo: &Path, args: &Value) -> Result<Value> {
    let src = m::scope(p)?;
    let _guard = record::writer(&src).await?;
    let results = scan(s, p, repo, None).await?;
    let Some(pin) = args.get("pin") else {
        return Ok(json!({"status":"ok","candidates":results}));
    };
    let pin = pin.as_str().context("missing pin")?;
    ensure!(
        pin.len() == 64
            && pin
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f')),
        "invalid pin"
    );
    let Some(c) = results.iter().find(|c| c["pin"] == pin) else {
        return Ok(json!({"status":"stale"}));
    };
    let name = field(c, "name")?;
    let path = m::checked(
        &src.state,
        &format!("skill-drafts/{}/{pin}/{name}/SKILL.md", src.scope),
    )?;
    let seq = |v: &Value| -> Result<String> {
        Ok(m::strings(v)?
            .iter()
            .map(|s| format!("`{s}`"))
            .collect::<Vec<_>>()
            .join(" → "))
    };
    let mut sequence = seq(&c["steps"])?;
    if !c["variant"].is_null() {
        sequence += &format!(
            "\n\nAlso observed\n\n{}\n\nCompare both paths. Preserve every required check.",
            seq(&c["variant"])?
        );
    }
    let owners = m::strings(&c["review_existing"])?;
    if !owners.is_empty() {
        sequence += &format!(
            "\n\nReview existing skills before creating another one: {}",
            owners.join(", ")
        );
    }
    let content = format!(
        include_str!("skill-draft.md"),
        name = name,
        context = field(c, "context")?,
        support = c["support"],
        sequence = sequence
    );
    let folder = path.parent().unwrap();
    if folder.exists() {
        if !path.is_file() || fs::read_to_string(&path)? != content {
            return Ok(json!({"status":"conflict"}));
        }
    } else {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
        fs::File::create_new(&path)?.write_all(content.as_bytes())?
    }
    Ok(json!({"status":"review_required","path":path,"name":name}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_single_optional_check_can_join_independent_sources() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let rows:Vec<_>=(0..3).map(|i|(json!({"key":i.to_string(),"id":i.to_string(),"source":i.to_string(),"workflow":{"context":"build","steps":["lint","compile"],"outcome":"verified"}}),json!("hash"))).collect();
        let grouped =
            |values: &[(Value, Value)], blocked| group("scope", values, blocked, dir.path());
        assert_eq!(grouped(&rows, BTreeSet::new())?.len(), 1);
        for step in ["inspect", "check-status", "execute", "approve"] {
            let mut other = rows.clone();
            other[2].0["workflow"]["steps"] = json!(["lint", step, "compile"]);
            assert_eq!(
                grouped(&other, BTreeSet::new())?.len(),
                usize::from(matches!(step, "inspect" | "check-status"))
            );
            assert!(grouped(&other, [signature(&other[2].0["workflow"])?].into())?.is_empty());
        }
        for (k, v) in [("id", json!("0")), ("source", json!(" 1 "))] {
            let mut duplicate = rows.clone();
            duplicate[2].0[k] = v;
            assert!(grouped(&duplicate, BTreeSet::new())?.is_empty());
        }
        Ok(())
    }
}
