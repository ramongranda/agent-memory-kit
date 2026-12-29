//! Operations on the currently bound vault. All mutations share the revision writer lock.
use crate::{
    backend::Session,
    record,
    revisions::{sensitive, Source, KEY},
};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    path::{Component, Path},
};

pub fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().with_context(|| format!("missing {k}"))
}
pub fn strings(v: &Value) -> Result<Vec<String>> {
    Ok(serde_json::from_value(v.clone())?)
}
pub fn checked(root: &Path, name: &str) -> Result<std::path::PathBuf> {
    let mut path = root.to_path_buf();
    for part in Path::new(name).components() {
        let Component::Normal(p) = part else {
            bail!("invalid path")
        };
        path.push(p);
        match fs::symlink_metadata(&path) {
            Ok(m) => ensure!(!m.is_symlink(), "unsafe path"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}
pub fn scope(profile: &Value) -> Result<Source> {
    Source::new(profile, &json!({"key":"index"}))
}
pub fn files(profile: &Value, src: &Source) -> Result<BTreeSet<String>> {
    crate::brief::paths(profile, src, &format!("Projects/{}", src.scope))
}
pub fn anchored(repo: &Path, row: &Value) -> Result<bool> {
    if let Some(obj) = row["anchors"].as_object() {
        let names = obj.keys().cloned().collect::<Vec<_>>();
        return Ok(record::fingerprints(repo, &names)? == row["anchors"]);
    }
    Ok(true)
}
pub async fn tool(s: &Session, name: &'static str, args: Value) -> Result<Value> {
    s.call(name, args.as_object().unwrap().clone()).await
}
pub fn inventory(profile: &Value) -> Result<Value> {
    let src = scope(profile)?;
    let mut managed = vec![];
    let mut legacy = vec![];
    for name in files(profile, &src)? {
        if fs::read_to_string(checked(&src.vault, &name)?)?.contains("<!-- amk:") {
            managed.push(name)
        } else {
            legacy.push(name)
        }
    }
    Ok(
        json!({"status":"ok","scope":src.scope,"managed":managed,"legacy":legacy,"mode":"read-only"}),
    )
}
pub(crate) fn manifest(note: &Value) -> Result<Value> {
    let body = field(note, "content")?;
    let (_, tail) = body
        .split_once("<!-- amk:recipe -->\n```json\n")
        .context("missing recipe")?;
    Ok(serde_json::from_str(
        tail.split_once("\n```").context("invalid recipe")?.0,
    )?)
}
async fn recipe(s: &Session, p: &Value, repo: &Path, args: &Value, propose: bool) -> Result<Value> {
    let src = scope(p)?;
    let name = field(args, "name")?;
    ensure!(KEY.is_match(name), "invalid recipe name");
    let id = format!("Projects/{}/Recipes/{name}.md", src.scope);
    let path = checked(&src.vault, &id)?;
    let _guard = if propose {
        Some(record::writer(&src).await?)
    } else {
        None
    };
    let stamp = chrono::Utc::now().to_rfc3339();
    if propose {
        let keys = strings(&args["keys"])?;
        let counter = field(args, "counterexample")?;
        let valid =
            |text: &str| !text.trim().is_empty() && text.chars().count() <= 300 && !sensitive(text);
        ensure!(
            (2..=5).contains(&keys.len())
                && keys.iter().collect::<BTreeSet<_>>().len() == keys.len()
                && valid(counter),
            "invalid evidence or counterexample"
        );
        if !args["steps"].is_null() {
            let steps = args["steps"].as_object().context("invalid steps")?;
            ensure!(
                steps.len() == 5
                    && [
                        "condition",
                        "diagnosis",
                        "failed_attempt",
                        "solution",
                        "verification"
                    ]
                    .iter()
                    .all(|k| steps.get(*k).and_then(Value::as_str).is_some_and(valid)),
                "invalid recipe steps"
            )
        }
        let mut sources = BTreeSet::new();
        let mut evidence = vec![];
        for key in keys {
            let source = Source::new(p, &json!({"key":key}))?;
            let (rows, checksum) = source.load(s).await?;
            let state = record::resolve(&rows, &source, &stamp, &stamp)?;
            let row = rows.iter().find(|r| r["id"] == state["revision"]);
            if state["status"] != "ok"
                || row.is_none()
                || !sources.insert(field(&state, "source")?.to_owned())
            {
                return Ok(json!({"status":"insufficient_evidence"}));
            }
            let row = row.unwrap();
            if !matches!(row["kind"].as_str(), Some("decision" | "observation"))
                || !anchored(repo, row)?
            {
                return Ok(json!({"status":"insufficient_evidence"}));
            }
            evidence.push(json!({"key":key,"revision":row["id"],"checksum":checksum}));
        }
        let mut data = json!({"evidence":evidence,"counterexample":counter});
        if !args["steps"].is_null() {
            data["steps"] = args["steps"].clone()
        }
        tool(s,"bm_write",json!({"identifier":id,"content":format!("# {name}\n\n<!-- amk:recipe -->\n```json\n{data}\n```\n"),"overwrite":false})).await?;
        return Ok(json!({"status":"proposed","name":name}));
    }
    if !path.exists() {
        return Ok(json!({"status":"empty"}));
    }
    let data = manifest(&tool(s, "bm_read", json!({"identifier":id})).await?)?;
    let mut evidence = vec![];
    for item in data["evidence"].as_array().context("missing evidence")? {
        let source = Source::new(p, item)?;
        let (rows, checksum) = source.load(s).await?;
        if checksum != item["checksum"] {
            return Ok(json!({"status":"stale"}));
        }
        let mut state = record::resolve(&rows, &source, &stamp, &stamp)?;
        state.as_object_mut().unwrap().remove("next_start");
        if state["revision"] != item["revision"] {
            return Ok(json!({"status":"stale"}));
        }
        let row = rows
            .iter()
            .find(|r| r["id"] == item["revision"])
            .context("missing revision")?;
        if !anchored(repo, row)? {
            return Ok(json!({"status":"stale"}));
        }
        evidence.push(state);
    }
    let mut out =
        json!({"status":"review","evidence":evidence,"counterexample":data["counterexample"]});
    if let Some(steps) = data.get("steps") {
        out["steps"] = steps.clone()
    }
    Ok(out)
}
async fn timeline(s: &Session, p: &Value, args: &Value) -> Result<Value> {
    let src = Source::new(p, args)?;
    let start = field(args, "start")?;
    let end = field(args, "end")?;
    let query = json!({"key":src.key,"scope":src.scope,"start":start,"end":end});
    let cursor = &args["cursor"];
    let mut known = args["known_at"].as_str().map(str::to_string);
    let mut limit = &args["limit"];
    if !cursor.is_null() {
        ensure!(
            query
                .as_object()
                .unwrap()
                .iter()
                .all(|(k, v)| cursor.get(k) == Some(v))
                && cursor["resume_at"].is_string()
                && cursor["checksum"].is_string()
                && cursor["limit"].is_i64(),
            "cursor mismatch"
        );
        let at = field(cursor, "known_at")?;
        ensure!(
            known.as_deref().is_none_or(|k| k == at),
            "cursor time mismatch"
        );
        known = Some(at.to_string());
        if limit.is_null() {
            limit = &cursor["limit"]
        }
    }
    let (rows, checksum) = src.load_at_checksum(s, cursor.get("checksum")).await?;
    if !cursor.is_null() && cursor["checksum"] != checksum {
        return Ok(json!({"status":"stale","checksum":checksum}));
    }
    ensure!(
        limit.is_null()
            || limit
                .as_i64()
                .is_some_and(|n| (1..=i32::MAX as i64).contains(&n)),
        "invalid limit"
    );
    let at = known.unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
    let request = serde_json::from_value(
        json!({"scope":src.scope,"key":src.key,"valid_at":start,"range_end":end,"known_at":at,"limit":limit,"resume_at":cursor["resume_at"],"revisions":rows}),
    )?;
    let mut out = crate::resolve(&request, true).map_err(anyhow::Error::msg)?;
    if !limit.is_null() {
        let next = out
            .as_object_mut()
            .unwrap()
            .remove("next_start")
            .context("missing page boundary")?;
        out["next_cursor"] = if next.is_null() {
            Value::Null
        } else {
            let mut token = query;
            token["known_at"] = json!(at);
            token["checksum"] = checksum.clone();
            token["limit"] = limit.clone();
            token["resume_at"] = next;
            token
        };
    }
    out["key"] = json!(src.key);
    out["status"] = json!("ok");
    out["known_at"] = json!(at);
    out["checksum"] = checksum;
    Ok(out)
}
fn ids(state: &Value) -> Result<BTreeSet<String>> {
    if state["status"] == "ok" {
        return Ok([field(state, "revision")?.to_string()].into());
    }
    Ok(state
        .get("revisions")
        .map(strings)
        .transpose()?
        .unwrap_or_default()
        .into_iter()
        .collect())
}
async fn audit(s: &Session, p: &Value, repo: &Path, args: &Value, inspect: bool) -> Result<Value> {
    let src = scope(p)?;
    let root = format!("Projects/{}", src.scope);
    let stamp = chrono::Utc::now().to_rfc3339();
    let mut report = format!(
        "# Memory review\n\nRepository scope `{}`\n\n| Source | State |\n|---|---|",
        src.scope
    );
    let list = if args["key"].is_null() {
        files(p, &src)?
    } else {
        [Source::new(p, args)?.identifier].into()
    };
    let mut found = false;
    let mut checked_count = 0;
    let mut details = vec![];
    for id in list {
        let path = checked(&src.vault, &id)?;
        if !path.is_file() {
            continue;
        }
        let key = path
            .file_stem()
            .and_then(|s| s.to_str())
            .context("invalid path")?;
        if !KEY.is_match(key) || !id.starts_with(&format!("{root}/")) {
            continue;
        }
        let body = fs::read_to_string(&path)?;
        if inspect
            && path
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|n| n == "Recipes")
            && body.contains("<!-- amk:recipe -->")
        {
            let res = recipe(s, p, repo, &json!({"name":key}), false).await;
            let status = res
                .as_ref()
                .ok()
                .and_then(|v| v["status"].as_str())
                .unwrap_or("invalid");
            report += &format!("\n| [{key}](<{id}>) | {status} |");
            continue;
        }
        if Path::new(&id).parent() != Some(Path::new(&root))
            || !body.contains("<!-- amk:revision -->")
        {
            continue;
        }
        let source = Source::new(p, &json!({"key":key}))?;
        let loaded = source.load(s).await;
        if inspect {
            let status: Result<String> = async {
                let (rows, _) = loaded?;
                let state = record::resolve(&rows, &source, &stamp, &stamp)?;
                if let Some(row) = rows.iter().find(|r| r["id"] == state["revision"]) {
                    if !anchored(repo, row)? {
                        return Ok("stale".into());
                    }
                }
                Ok(field(&state, "status")?.into())
            }
            .await;
            report += &format!(
                "\n| [{key}](<{id}>) | {} |",
                status.as_deref().unwrap_or("invalid")
            );
            continue;
        }
        let (rows, _) = loaded?;
        found |= !rows.is_empty();
        for row in &rows {
            let resolution = row["resolution"] == true;
            let parents: BTreeSet<_> = row
                .get("supersedes")
                .map(strings)
                .transpose()?
                .unwrap_or_default()
                .into_iter()
                .collect();
            if !resolution && parents.is_empty() {
                continue;
            }
            checked_count += 1;
            let at = field(row, "valid_from")?;
            let known = field(row, "recorded_at")?;
            let op = field(row, "id")?.to_string();
            let active = ids(&record::resolve(&rows, &source, at, known)?)?;
            let mut reason = None;
            let mut expected = if resolution {
                let others: Vec<_> = rows
                    .iter()
                    .filter(|r| !std::ptr::eq(*r, row))
                    .cloned()
                    .collect();
                let before = ids(&record::resolve(&others, &source, at, known)?)?;
                let reviewed: BTreeSet<_> = if let Some(v) = row.get("reviewed_revisions") {
                    strings(v)?.into_iter().collect()
                } else {
                    parents.clone()
                };
                if reviewed.len() < 2 || !reviewed.is_subset(&before) {
                    reason = Some("invalid_reviewed_revisions")
                } else if reviewed != parents {
                    reason = Some("supersession_mismatch")
                }
                before
                    .difference(&reviewed)
                    .cloned()
                    .collect::<BTreeSet<_>>()
            } else {
                rows.iter()
                    .filter(|r| r["recorded_at"] == row["recorded_at"])
                    .filter_map(|r| r["id"].as_str())
                    .filter(|id| active.contains(*id))
                    .map(str::to_owned)
                    .collect()
            };
            expected.insert(op.clone());
            if expected != active || reason.is_some() {
                details.push(json!({"key":key,"revision":op,"reason":reason.unwrap_or("active_revisions_mismatch"),"missing":expected.difference(&active).collect::<Vec<_>>(),"unexpected":active.difference(&expected).collect::<Vec<_>>()}))
            }
        }
    }
    if inspect {
        return Ok(json!(report));
    }
    Ok(
        json!({"status":if !details.is_empty(){"fail"}else if !args["key"].is_null()&&!found{"empty"}else{"pass"},"checked":checked_count,"failures":details.iter().map(|d|&d["revision"]).collect::<Vec<_>>(),"failure_details":details}),
    )
}
pub async fn run(s: &Session, p: &Value, repo: &Path, action: &str, args: &Value) -> Result<Value> {
    match action {
        "recipe" | "propose" => recipe(s, p, repo, args, action == "propose").await,
        "timeline" => timeline(s, p, args).await,
        "regressions" | "inspect" => audit(s, p, repo, args, action == "inspect").await,
        _ => bail!("unknown action"),
    }
}
