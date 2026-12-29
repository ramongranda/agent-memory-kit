//! Assemble a ranked, byte-bounded context packet for CLI and MCP callers.
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Candidates {
    items: Vec<(f64, Value)>,
    conflicts: BTreeMap<String, Value>,
    budget: usize,
    mode: String,
    degraded: Vec<String>,
    has_paths: bool,
}

impl Candidates {
    pub fn packet(mut self) -> Value {
        let fits = |v: &Value| v.to_string().len() <= self.budget;
        let mut answer = json!({"status":"empty","items":[],"conflicts":[],"mode":self.mode,"degraded":self.degraded});
        let has_items = !self.items.is_empty();
        if !self.conflicts.is_empty() {
            answer["status"] = json!("conflict");
        }
        let mut included = Vec::new();
        for key in self.conflicts.keys() {
            let mut trial = answer.clone();
            trial["conflicts"].as_array_mut().unwrap().push(json!(key));
            if fits(&trial) {
                answer = trial;
                included.push(key);
            }
        }
        fn label(item: &Value) -> &str {
            item.get("key")
                .unwrap_or(&item["path"])
                .as_str()
                .unwrap_or("")
        }
        self.items
            .sort_by(|(a, x), (b, y)| b.total_cmp(a).then_with(|| label(x).cmp(label(y))));
        for (_, item) in self.items {
            let mut trial = answer.clone();
            if self.conflicts.is_empty() {
                trial["status"] = json!("ok");
            }
            trial["items"].as_array_mut().unwrap().push(item);
            if fits(&trial) {
                answer = trial;
                if answer["items"].as_array().unwrap().len() == 5 {
                    break;
                }
            }
        }
        for key in included {
            let mut trial = answer.clone();
            trial["conflict_details"][key] = self.conflicts[key].clone();
            if fits(&trial) {
                answer = trial;
            }
        }
        if answer["status"] == "empty" {
            answer["empty_reason"] = json!(if has_items {
                "budget"
            } else if self.has_paths {
                "no_match"
            } else {
                "scope_empty"
            });
        }
        answer
    }
}

use crate::{
    backend::NoteReader,
    revisions::{sensitive, Source, KEY},
};
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, VecDeque},
    fs,
    path::{Component, Path},
    process::Command,
};

fn disk_file(vault: &Path, name: &str) -> bool {
    let p = vault.join(name);
    Path::new(name)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
        && p.is_file()
        && p.canonicalize().is_ok_and(|v| v == p)
}
fn visible(src: &Source, name: &str) -> Result<bool> {
    if !name.starts_with("Global/Reviewed/") {
        return Ok(true);
    }
    let stem = Path::new(name).file_stem().unwrap().to_str().unwrap();
    let realm = format!(
        "{:x}",
        Sha256::digest(src.vault.as_os_str().as_encoded_bytes())
    );
    let manifest = src
        .state
        .join("publication")
        .join(realm)
        .join(format!("{stem}.json"));
    if !manifest.is_file() {
        return Ok(false);
    }
    let data: Value = serde_json::from_slice(&fs::read(manifest)?)?;
    let content = fs::read_to_string(src.vault.join(name))?.replace("\r\n", "\n");
    let plain = content
        .strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---\n"))
        .map_or(content.as_str(), |(_, s)| s);
    if data["path"] != name
        || plain.trim()
            != format!(
                "# {stem}\n\n{}",
                data["summary"].as_str().context("missing summary")?
            )
    {
        return Ok(false);
    }
    for entry in data["sources"]
        .as_array()
        .context("missing publication sources")?
    {
        let p = entry["path"].as_str().context("missing source path")?;
        let marker = entry["marker"].as_str().context("missing marker")?;
        if !disk_file(&src.vault, p)
            || src.state.join(format!("forgotten-{marker}")).exists()
            || entry["hash"] != format!("{:x}", Sha256::digest(fs::read(src.vault.join(p))?))
        {
            return Ok(false);
        }
    }
    Ok(true)
}
pub(crate) fn paths(profile: &Value, src: &Source, root: &str) -> Result<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    let mut dirs = vec![src.vault.join(root)];
    while let Some(dir) = dirs.pop() {
        if !dir.exists() {
            continue;
        }
        ensure!(dir.canonicalize()? == dir, "path outside scope");
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let p = entry.path();
            let ty = entry.file_type()?;
            if ty.is_dir() {
                dirs.push(p);
                continue;
            }
            if !ty.is_file() || p.extension().is_none_or(|e| e != "md") {
                continue;
            }
            let name = p
                .strip_prefix(&src.vault)?
                .to_str()
                .context("invalid note path")?;
            let key = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if Path::new(name).parent() == Some(Path::new(root))
                && KEY.is_match(key)
                && Source::new(profile, &json!({"key":key}))?.marker.exists()
            {
                continue;
            }
            found.insert(name.into());
        }
    }
    for name in profile["shared_notes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if name.starts_with("Global/")
            && name.ends_with(".md")
            && disk_file(&src.vault, name)
            && visible(src, name)?
        {
            found.insert(name.into());
        }
    }
    Ok(found)
}
fn changed(repo: &Path) -> Result<BTreeSet<String>> {
    let out = Command::new("git")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(repo)
        .args(["status", "--porcelain=v1", "-z", "--untracked-files=normal"])
        .output()?;
    let mut paths = BTreeSet::new();
    if out.status.success() {
        let mut entries = out.stdout.split(|b| *b == 0);
        while let Some(entry) = entries.next() {
            if entry.len() < 4 {
                continue;
            }
            paths.insert(String::from_utf8_lossy(&entry[3..]).into_owned());
            if entry[..2].iter().any(|b| matches!(b, b'R' | b'C')) {
                if let Some(old) = entries.next() {
                    paths.insert(String::from_utf8_lossy(old).into_owned());
                }
            }
            if paths.len() >= 64 {
                break;
            }
        }
    }
    Ok(paths)
}
fn possible_history(paths: &BTreeSet<String>, root: &Path, vault: &Path) -> bool {
    let mut remaining = 512 * 1024;
    for (i, name) in paths
        .iter()
        .filter(|p| Path::new(p).parent() == Some(root))
        .enumerate()
    {
        let p = vault.join(name);
        if i >= 256
            || !disk_file(vault, name)
            || fs::metadata(&p).map_or(true, |m| m.len() > remaining)
        {
            return true;
        }
        let Ok(bytes) = fs::read(p) else { return true };
        if bytes.len() as u64 > remaining || bytes.windows(9).any(|s| s == b"<!-- amk:") {
            return true;
        }
        remaining -= bytes.len() as u64;
    }
    false
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    task: String,
    files: Option<Vec<String>>,
    #[serde(default = "default_budget")]
    budget: usize,
    valid_at: Option<String>,
    known_at: Option<String>,
}
fn default_budget() -> usize {
    1200
}

pub async fn retrieve(
    session: &impl NoteReader,
    profile: &Value,
    repo: &Path,
    args: &Value,
) -> Result<Value> {
    let query: Query = serde_json::from_value(args.clone())?;
    let task = query.task.as_str();
    let budget = query.budget;
    let names = query.files.unwrap_or_default();
    ensure!(names.len() <= 64, "too many files");
    let mut files: BTreeSet<_> = names.into_iter().collect();
    ensure!(
        task.chars().count() <= 4096
            && !sensitive(task)
            && !task.trim().is_empty()
            && (128..=1200).contains(&budget),
        "unsupported query or budget"
    );
    let historical = query.valid_at.is_some() || query.known_at.is_some();
    if !historical && profile["worktree_anchors"] != false && repo.join(".git").exists() {
        files.extend(changed(repo)?);
    }
    let now = chrono::Utc::now().to_rfc3339();
    let valid = query.valid_at.as_deref().unwrap_or(&now);
    let known = query.known_at.as_deref().unwrap_or(&now);
    let src = Source::new(profile, &json!({"key":"index"}))?;
    let root = format!("Projects/{}", src.scope);
    let allowed = paths(profile, &src, &root)?;
    let mut packet = Candidates {
        items: vec![],
        conflicts: BTreeMap::new(),
        mode: profile["mode"].as_str().unwrap_or("text").into(),
        budget,
        degraded: vec![],
        has_paths: !allowed.is_empty(),
    };
    if packet.mode == "text"
        && files.is_empty()
        && (allowed.is_empty()
            || historical && !possible_history(&allowed, Path::new(&root), &src.vault))
    {
        return Ok(packet.packet());
    }
    let search = |mode: &str| {
        session.call(
            "bm_search",
            json!({"query":task,"path":root,"mode":mode,"page_size":20})
                .as_object()
                .unwrap()
                .clone(),
        )
    };
    let result = match search(&packet.mode).await {
        Err(_) if packet.mode == "hybrid" => {
            packet.mode = "text".into();
            packet.degraded.push("semantic".into());
            search("text").await?
        }
        r => r?,
    };
    let prefix = format!(
        "{}/",
        profile["project"].as_str().context("missing project")?
    );
    let mut queue = VecDeque::new();
    let mut ranks = BTreeMap::new();
    for hit in result["results"].as_array().into_iter().flatten() {
        let p = hit["file_path"].as_str().unwrap_or("");
        let p = p.strip_prefix(&prefix).unwrap_or(p);
        if allowed.contains(p) {
            queue.push_back(p.to_owned());
            if Path::new(p).parent() == Some(Path::new(&root)) {
                let rank = ranks.len() + 1;
                ranks
                    .entry(
                        Path::new(p)
                            .file_stem()
                            .unwrap()
                            .to_str()
                            .unwrap()
                            .to_owned(),
                    )
                    .or_insert(rank);
            }
        }
    }
    queue.extend(allowed.iter().filter(|s| s.starts_with("Global/")).cloned());
    let mut depth: BTreeMap<_, usize> = queue.iter().take(3).map(|p| (p.clone(), 0)).collect();
    let mut seen = BTreeSet::new();
    static JOIN: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)\b(and|with|junto|con|y)\b").unwrap());
    let limit = if JOIN.is_match(task) {
        profile["graph_hops"].as_u64().unwrap_or(1) as usize
    } else {
        1
    };
    while let Some(p) = queue.pop_front() {
        if seen.len() >= 30 {
            break;
        }
        if !seen.insert(p.clone()) || !disk_file(&src.vault, &p) {
            continue;
        }
        let raw = session
            .call(
                "bm_read",
                json!({"identifier":p}).as_object().unwrap().clone(),
            )
            .await?;
        let body = raw["content"].as_str().context("missing note content")?;
        if body.contains("<!-- amk:recipe -->") || body.contains("<!-- amk:revision -->") {
            continue;
        }
        if Path::new(&p).parent() == Some(Path::new(&root)) {
            ranks.remove(Path::new(&p).file_stem().unwrap().to_str().unwrap());
        }
        if sensitive(body) || historical {
            continue;
        }
        if let Some(mut item) = crate::passages::passage(body, task, p.starts_with("Global/")) {
            let hash = format!("{:x}", Sha256::digest(p.as_bytes()));
            item["ref"] = json!(format!("note-{}@{}", &hash[..20], item["line"]));
            item["path"] = json!(p);
            item["checksum"] = raw["checksum"].clone();
            item["kind"] = json!("legacy");
            packet.items.push((1. / (60 + seen.len()) as f64, item));
        }
        let d = depth.get(&p).copied().unwrap_or(limit);
        if profile["graph"] == true && d < limit {
            for next in crate::passages::neighbours(body, &p, &allowed) {
                if depth.len() < 30 && !depth.contains_key(&next) {
                    depth.insert(next.clone(), d + 1);
                    queue.push_back(next);
                }
            }
        }
    }
    let mut keys: BTreeSet<_> = ranks.keys().cloned().collect();
    if !files.is_empty() {
        for p in &allowed {
            let path = Path::new(p);
            if path.parent() == Some(Path::new(&root))
                && disk_file(&src.vault, p)
                && fs::read_to_string(src.vault.join(p))?.contains("<!-- amk:revision -->")
            {
                keys.insert(path.file_stem().unwrap().to_str().unwrap().into());
            }
        }
    }
    for key in keys {
        if !KEY.is_match(&key) {
            continue;
        }
        let source = Source::new(profile, &json!({"key":key}))?;
        let resolved = async {
            let (rows, checksum) = source.load(session).await?;
            let state = crate::record::resolve(&rows, &source, valid, known)?;
            Ok::<_, anyhow::Error>((rows, checksum, state))
        }
        .await;
        let Ok((rows, checksum, state)) = resolved else {
            if !packet.degraded.iter().any(|s| s == "invalid-source") {
                packet.degraded.push("invalid-source".into())
            }
            continue;
        };
        if state["status"] == "conflict" && ranks.contains_key(&key) {
            packet.conflicts.insert(key.clone(),json!({"reason":"competing_revisions","revisions":state["revisions"],"checksum":checksum}));
        }
        if state["status"] != "ok" {
            continue;
        }
        let row = rows
            .iter()
            .find(|r| r["id"] == state["revision"])
            .context("missing revision")?;
        let anchor = row["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|s| files.contains(s));
        if !anchor && !ranks.contains_key(&key) {
            continue;
        }
        if let Some(anchors) = row["anchors"].as_object() {
            let names: Vec<_> = anchors.keys().cloned().collect();
            let current = crate::record::fingerprints(repo, &names)?;
            let diff: Vec<_> = names
                .iter()
                .filter(|k| anchors[*k] != current[*k])
                .collect();
            if !diff.is_empty() {
                packet
                    .conflicts
                    .insert(key, json!({"reason":"changed_files","files":diff}));
                continue;
            }
        }
        let score = ranks.get(&key).map_or(0., |r| 1. / (60 + r) as f64)
            + if anchor { 1. / 61. } else { 0. };
        packet.items.push((score,json!({"key":key,"text":row["text"],"reason":row["reason"],"source":row["source"],"revision":row["id"],"checksum":checksum,"path":source.identifier})));
    }
    Ok(packet.packet())
}

pub async fn expand(
    session: &impl NoteReader,
    profile: &Value,
    repo: &Path,
    args: &Value,
) -> Result<Value> {
    if let Some(reference) = args["ref"].as_str() {
        let src = Source::new(profile, &json!({"key":"index"}))?;
        let (base, line) = reference.split_once('@').unwrap_or((reference, ""));
        for path in paths(profile, &src, &format!("Projects/{}", src.scope))? {
            let hash = format!("{:x}", Sha256::digest(path.as_bytes()));
            if base != format!("note-{}", &hash[..20]) || !disk_file(&src.vault, &path) {
                continue;
            }
            let note = session
                .call(
                    "bm_read",
                    json!({"identifier":path}).as_object().unwrap().clone(),
                )
                .await?;
            let body = note["content"].as_str().context("missing note content")?;
            if args["checksum"] != note["checksum"] || body.contains("<!-- amk:") {
                return Ok(json!({"status":"stale"}));
            }
            if sensitive(body) {
                return Ok(json!({"status":"rejected"}));
            }
            let content = if line.is_empty() {
                Some(body.chars().take(2400).collect())
            } else {
                line.parse::<usize>()
                    .ok()
                    .and_then(|n| crate::passages::excerpt(body, n))
            };
            return Ok(match content {
                Some(text) => {
                    json!({"status":"ok","path":path,"content":text,"checksum":note["checksum"]})
                }
                None => json!({"status":"empty"}),
            });
        }
        return Ok(json!({"status":"empty"}));
    }
    let src = Source::new(profile, args)?;
    let (rows, checksum) = src.load(session).await?;
    if rows.is_empty() {
        return Ok(json!({"status":"empty"}));
    }
    if checksum != args["checksum"] {
        return Ok(json!({"status":"stale","checksum":checksum}));
    }
    let stamp = chrono::Utc::now().to_rfc3339();
    let state = crate::record::resolve(
        &rows,
        &src,
        args["valid_at"].as_str().unwrap_or(&stamp),
        args["known_at"].as_str().unwrap_or(&stamp),
    )?;
    if state["status"] != "ok" || state["revision"] != args["revision"] {
        return Ok(json!({"status":"stale"}));
    }
    let row = rows
        .iter()
        .find(|r| r["id"] == state["revision"])
        .context("missing revision")?;
    if let Some(anchors) = row["anchors"].as_object() {
        let names: Vec<_> = anchors.keys().cloned().collect();
        if crate::record::fingerprints(repo, &names)? != row["anchors"] {
            return Ok(json!({"status":"stale"}));
        }
    }
    Ok(json!({"status":"ok","revision":row,"checksum":checksum}))
}
