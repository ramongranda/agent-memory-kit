//! Append ordinary decisions and reviewed conflict resolutions to the existing journal format.
use super::{
    backend::Session,
    revisions::{sensitive, Source},
};
use anyhow::{anyhow, ensure, Context, Result};
use chrono::{DateTime, Days, SecondsFormat, Utc};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Component, Path},
    time::Duration,
};
use uuid::Uuid;

#[derive(Deserialize)]
struct Input {
    op: Uuid,
    text: String,
    reason: String,
    source: String,
    #[serde(default = "decision")]
    kind: String,
    files: Option<Vec<String>>,
    base: Option<String>,
    effective: Option<String>,
    revisions: Option<Vec<String>>,
    checksum: Option<String>,
}
fn decision() -> String {
    "decision".into()
}
pub(crate) fn fingerprints(repo: &Path, files: &[String]) -> Result<Value> {
    let mut result = json!({});
    for name in files {
        let mut path = repo.to_path_buf();
        for part in Path::new(name).components() {
            match part {
                Component::Normal(p) => path.push(p),
                Component::CurDir => continue,
                _ => anyhow::bail!("invalid file anchor"),
            }
            match fs::symlink_metadata(&path) {
                Ok(meta) => ensure!(!meta.is_symlink(), "invalid file anchor"),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
        }
        let hash = if path.is_file() {
            let mut f = File::open(path)?;
            let mut digest = Sha256::new();
            io::copy(&mut f, &mut digest)?;
            Some(format!("{:x}", digest.finalize()))
        } else {
            None
        };
        result[name] = json!(hash);
    }
    Ok(result)
}
pub(crate) async fn writer(source: &Source) -> Result<File> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&source.state)?;
    let realm = Sha256::digest(source.vault.as_os_str().as_encoded_bytes());
    let file = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(source.state.join(format!("{realm:x}.lock")))?;
    loop {
        match rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(file),
            Err(rustix::io::Errno::WOULDBLOCK) => {
                tokio::time::sleep(Duration::from_millis(50)).await
            }
            Err(e) => return Err(e.into()),
        }
    }
}
pub(crate) fn resolve(rows: &[Value], src: &Source, at: &str, stamp: &str) -> Result<Value> {
    let query = serde_json::from_value(
        json!({"scope":src.scope,"key":src.key,"valid_at":at,"known_at":stamp,"include_next_start":true,"revisions":rows}),
    )?;
    crate::resolve(&query, false).map_err(|e| anyhow!("{e}"))
}
pub(crate) fn validate_workflow(flow: &Value) -> Result<()> {
    static LABEL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^[a-z][a-z0-9]*(?:-[a-z0-9]+)*\z").unwrap()
    });
    ensure!(
        flow.as_object().is_some_and(|o| o.len() == 3)
            && matches!(flow["outcome"].as_str(), Some("verified" | "failed")),
        "invalid workflow fields"
    );
    let steps = flow["steps"].as_array().context("missing workflow steps")?;
    ensure!((2..=32).contains(&steps.len()), "expected 2..32 steps");
    for label in std::iter::once(&flow["context"]).chain(steps) {
        ensure!(
            label
                .as_str()
                .is_some_and(|s| s.len() <= 48 && LABEL.is_match(s) && !sensitive(s)),
            "invalid workflow labels"
        );
    }
    Ok(())
}
pub async fn write(
    session: &Session,
    profile: &Value,
    repo: &Path,
    src: &Source,
    action: &str,
    request: &Value,
) -> Result<Value> {
    let input: Input = serde_json::from_value(request.clone())?;
    let resolving = action == "resolve-conflict";
    let workflow = &request["workflow"];
    if !workflow.is_null() {
        validate_workflow(workflow)?;
        ensure!(
            !resolving
                && input.kind == "observation"
                && input.files.as_ref().is_some_and(|v| !v.is_empty()),
            "workflow observations require existing file anchors"
        );
    }
    let allowed = if resolving {
        &[
            "key",
            "revisions",
            "checksum",
            "text",
            "reason",
            "source",
            "op",
            "files",
            "effective",
        ][..]
    } else {
        &[
            "key",
            "text",
            "reason",
            "source",
            "op",
            "base",
            "effective",
            "kind",
            "files",
            "workflow",
        ][..]
    };
    ensure!(
        request
            .as_object()
            .is_some_and(|o| o.keys().all(|k| allowed.contains(&k.as_str()))),
        "unsupported fields"
    );
    let reviewed = if resolving {
        let ids = input
            .revisions
            .as_ref()
            .context("missing reviewed revisions")?;
        let unique: BTreeSet<_> = ids.iter().collect();
        ensure!(
            ids.len() >= 2
                && ids.len() == unique.len()
                && ids.iter().all(|id| !id.is_empty())
                && input.checksum.as_ref().is_some_and(|s| !s.is_empty()),
            "distinct revisions and checksum required"
        );
        Some(unique.into_iter().cloned().collect::<Vec<_>>())
    } else {
        None
    };
    let files = input.files.as_deref().unwrap_or(&[]);
    let kind = if resolving { "decision" } else { &input.kind };
    ensure!(
        matches!(
            kind,
            "decision" | "preference" | "recipe" | "handoff" | "observation"
        ) && files.len() <= 16,
        "unsupported input"
    );
    for value in [&input.text, &input.reason, &input.source]
        .into_iter()
        .chain(files.iter())
    {
        ensure!(
            !value.trim().is_empty()
                && value.chars().count() <= 2048
                && !value.contains(['\n', '\r'])
                && !value.contains("<!--")
                && !sensitive(value),
            "unsupported or sensitive input"
        );
    }
    for file in files {
        ensure!(
            Path::new(file)
                .components()
                .all(|c| matches!(c, Component::CurDir | Component::Normal(_))),
            "invalid file anchor"
        );
    }
    if let Some(at) = &input.effective {
        DateTime::parse_from_rfc3339(at).context("effective timestamp needs timezone")?;
    }
    let _guard = writer(src).await?;
    if src.marker.try_exists()? {
        return Ok(json!({"status":"forgotten"}));
    }
    let (mut rows, checksum) = src.load(session).await?;
    let op = input.op.to_string();
    let mut payload = json!({"text":input.text,"reason":input.reason,"source":input.source,"kind":kind,"files":files});
    if !workflow.is_null() {
        payload["workflow"] = workflow.clone();
    }
    if let Some(prior) = rows.iter().find(|r| r["id"] == op) {
        let same = payload
            .as_object()
            .unwrap()
            .iter()
            .all(|(k, v)| prior.get(k) == Some(v))
            && &prior["workflow"] == workflow
            && prior["effective_input"] == json!(input.effective)
            && if prior["resolution"] == true {
                prior["supersedes"] == json!(reviewed)
            } else {
                reviewed.is_none()
            };
        return Ok(json!({"status":if same{"unchanged"}else{"conflict"},"checksum":checksum}));
    }
    let base = if resolving {
        &input.checksum
    } else {
        &input.base
    };
    if checksum != json!(base) {
        return Ok(json!({"status":if resolving{"stale"}else{"conflict"},"checksum":checksum}));
    }
    let now = Utc::now();
    let stamp = now.to_rfc3339_opts(SecondsFormat::Micros, false);
    let at = input.effective.as_deref().unwrap_or(&stamp);
    let mut parents = json!(reviewed.as_deref().unwrap_or(&[]));
    let mut end = if kind == "handoff" {
        Some(
            now.checked_add_days(Days::new(profile["handoff_days"].as_u64().unwrap_or(14)))
                .context("invalid handoff expiry")?
                .to_rfc3339_opts(SecondsFormat::Micros, false),
        )
    } else {
        None
    };
    if !rows.is_empty() {
        if input.effective.is_some() && !resolving {
            let mut current = resolve(&rows, src, &stamp, &stamp)?;
            if current["status"] == "conflict" {
                current.as_object_mut().unwrap().remove("next_start");
                current["checksum"] = checksum;
                return Ok(current);
            }
        }
        let target = resolve(&rows, src, at, &stamp)?;
        let competing = target["revisions"].as_array();
        if let Some(ids) = &reviewed {
            if !ids
                .iter()
                .all(|id| competing.is_some_and(|a| a.contains(&json!(id))))
            {
                return Ok(json!({"status":"stale","checksum":checksum}));
            }
        } else if competing.is_some_and(|v| !v.is_empty()) {
            return Ok(json!({"status":"conflict","revisions":competing,"checksum":checksum}));
        } else if target["status"] == "ok" {
            parents = json!([target["revision"]]);
        }
        if let Some(boundary) = target["next_start"].as_str() {
            let boundary_time = DateTime::parse_from_rfc3339(boundary)?;
            if end
                .as_deref()
                .map(DateTime::parse_from_rfc3339)
                .transpose()?
                .is_none_or(|t| boundary_time < t)
            {
                end = Some(boundary.into());
            }
        }
    }
    let mut revision = payload;
    for (field, value) in [
        ("id", json!(op)),
        ("scope", json!(src.scope)),
        ("key", json!(src.key)),
        ("recorded_at", json!(stamp)),
        ("anchors", fingerprints(repo, files)?),
        ("effective_input", json!(input.effective)),
        ("valid_from", json!(at)),
        ("valid_to", json!(end)),
        ("supersedes", parents),
    ] {
        revision[field] = value;
    }
    if !workflow.is_null() {
        ensure!(
            revision["anchors"]
                .as_object()
                .is_some_and(|a| a.values().all(Value::is_string)),
            "missing workflow anchor"
        );
    }
    if resolving {
        revision["resolution"] = json!(true);
        revision["reviewed_revisions"] = json!(reviewed);
    }
    rows.push(revision.clone());
    resolve(&rows, src, at, &stamp)?;
    let section = format!(
        "\n## {op}\n{}\n\n{}\n\n<!-- amk:revision -->\n```json\n{revision}\n```\n",
        input.text, input.reason
    );
    let mut args = Map::from_iter([("identifier".into(), json!(src.identifier))]);
    let operation = if checksum.is_null() {
        args.extend([
            ("title".into(), json!(src.key)),
            ("content".into(), json!(format!("# {}\n{section}", src.key))),
            ("overwrite".into(), json!(false)),
        ]);
        "bm_write"
    } else {
        args.extend([
            ("command".into(), json!("append")),
            ("content".into(), json!(section)),
            ("expected_checksum".into(), checksum.clone()),
        ]);
        "bm_edit"
    };
    if let Err(e) = session.call(operation, args).await {
        if resolving && operation == "bm_edit" {
            let (latest, updated) = src.load(session).await?;
            if latest.contains(&revision) {
                return Ok(json!({"status":"unchanged","checksum":updated}));
            }
            if updated != checksum {
                return Ok(json!({"status":"stale","checksum":updated}));
            }
        }
        return Err(e);
    }
    let (stored, updated) = src.load(session).await?;
    if !stored.contains(&revision) {
        return Ok(json!({"status":"conflict","checksum":updated}));
    }
    let mut result = json!({"status":if checksum.is_null(){"created"}else{"updated"},"checksum":updated,"revision":op});
    if workflow["outcome"] == "verified" {
        // The observation has committed. A failed suggestion must never invite a duplicate write.
        match crate::patterns::scan(session, profile, repo, Some((&src.key, &op))).await {
            Ok(candidates) => {
                if let Some(candidate) = candidates.into_iter().find(|c| {
                    c["support"] == 3
                        && c["keys"]
                            .as_array()
                            .is_some_and(|a| a.contains(&json!(src.key)))
                }) {
                    result["skill_proposal"] = candidate;
                }
            }
            Err(_) => result["pattern_status"] = json!("unavailable"),
        }
    }
    Ok(result)
}
