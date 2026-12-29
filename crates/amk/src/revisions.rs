//! Read managed Markdown revisions through the verified, scoped Basic Memory service.
use crate::backend::Session;
use anyhow::{ensure, Context, Result};
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::LazyLock};
use uuid::Uuid;

pub(crate) static KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9._-]{0,95}\z").unwrap());
pub(crate) static BLOCK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^<!-- amk:revision -->\n```json\n([^\n]+)\n```$").unwrap());
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)-----BEGIN .*PRIVATE KEY|\b(?:AKIA|ASIA)[A-Z0-9]{16}\b|\b(?:gh[pousr]_|github_pat_|sk-)[\w-]{16,}|(?:password|api[_-]?key|token)\s*[:=]\s*\S+").unwrap()
});

fn records(content: &str, scope: &str, key: &str) -> Result<Vec<Value>> {
    ensure!(!SECRET.is_match(content), "sensitive source excluded");
    let mut rows = Vec::new();
    for block in BLOCK.captures_iter(content) {
        let row: Value = serde_json::from_str(&block[1]).context("invalid revision JSON")?;
        ensure!(
            row["scope"] == scope && row["key"] == key,
            "unrecognized note format"
        );
        if row.get("anchors").is_some() {
            let field = |name: &str| row[name].as_str().context("missing revision field");
            let visible = format!(
                "## {}\n{}\n\n{}\n\n<!-- amk:revision -->",
                field("id")?,
                field("text")?,
                field("reason")?
            );
            ensure!(content.contains(&visible), "edited revision needs review");
        }
        rows.push(row);
    }
    ensure!(!rows.is_empty(), "unrecognized note format");
    Ok(rows)
}

fn summarize(
    action: &str,
    key: &str,
    rows: &[Value],
    checksum: &Value,
    request: &Value,
) -> Result<Value> {
    if rows.is_empty() {
        return Ok(json!({"status":if action=="compare"{"stale"}else{"empty"}}));
    }
    if action == "review" {
        let mut revisions = Vec::new();
        for r in rows {
            revisions.push(json!({"id":r.get("id").context("missing revision id")?,"source":r.get("source").context("missing revision source")?,"kind":r.get("kind").context("missing revision kind")?}));
        }
        return Ok(json!({"status":"ok","checksum":checksum,"revisions":revisions}));
    }
    if checksum != &request["checksum"] {
        return Ok(json!({"status":"stale","checksum":checksum}));
    }
    let ids = request["revisions"]
        .as_array()
        .context("two distinct revision IDs required")?;
    ensure!(
        ids.len() == 2
            && ids[0] != ids[1]
            && ids
                .iter()
                .all(|v| v.as_str().is_some_and(|s| !s.is_empty())),
        "two distinct revision IDs required"
    );
    let mut revisions = Vec::new();
    for id in ids {
        let Some(row) = rows.iter().rev().find(|r| &r["id"] == id) else {
            return Ok(json!({"status":"empty"}));
        };
        let mut evidence = json!({});
        for field in [
            "id",
            "text",
            "reason",
            "source",
            "recorded_at",
            "valid_from",
            "valid_to",
        ] {
            evidence[field] = row[field].clone();
        }
        revisions.push(evidence);
    }
    Ok(json!({"status":"ok","key":key,"checksum":checksum,"revisions":revisions}))
}
pub struct Source {
    pub key: String,
    pub scope: String,
    pub vault: std::path::PathBuf,
    pub state: std::path::PathBuf,
    pub identifier: String,
    pub marker: std::path::PathBuf,
}
impl Source {
    pub fn new(profile: &Value, request: &Value) -> Result<Self> {
        let key = request["key"]
            .as_str()
            .filter(|s| KEY.is_match(s))
            .context("invalid decision key")?;
        let scope =
            Uuid::parse_str(profile["scope"].as_str().context("missing scope")?)?.to_string();
        let vault =
            Path::new(profile["vault"].as_str().context("missing vault")?).canonicalize()?;
        let state = Path::new(profile["state"].as_str().context("missing state")?);
        let rel = format!("Projects/{scope}/{key}.md");
        let marker = state.join(format!(
            "forgotten-{:x}",
            Sha256::digest(format!("{scope}/{key}").as_bytes())
        ));
        let mut path = vault.clone();
        for part in Path::new(&rel).components() {
            path.push(part);
            match std::fs::symlink_metadata(&path) {
                Ok(meta) => ensure!(!meta.is_symlink(), "path outside scope"),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(Self {
            key: key.into(),
            scope,
            vault,
            state: state.into(),
            identifier: rel,
            marker,
        })
    }
    pub async fn load(
        &self,
        session: &impl crate::backend::NoteReader,
    ) -> Result<(Vec<Value>, Value)> {
        self.load_at_checksum(session, None).await
    }
    pub async fn load_at_checksum(
        &self,
        session: &impl crate::backend::NoteReader,
        expected: Option<&Value>,
    ) -> Result<(Vec<Value>, Value)> {
        let file = self.vault.join(&self.identifier);
        let mut rows = Vec::new();
        let mut checksum = Value::Null;
        if !self.marker.try_exists()? && file.try_exists()? {
            ensure!(file.canonicalize()? == file, "path outside scope");
            if file.is_file() {
                let note = session
                    .call(
                        "bm_read",
                        serde_json::Map::from_iter([("identifier".into(), json!(self.identifier))]),
                    )
                    .await?;
                checksum = json!(note["checksum"].as_str().context("missing note checksum")?);
                if expected.is_some_and(|v| v != &checksum) {
                    return Ok((rows, checksum));
                }
                rows = records(
                    note["content"].as_str().context("missing note content")?,
                    &self.scope,
                    &self.key,
                )?;
            }
        }
        Ok((rows, checksum))
    }
}
pub fn sensitive(text: &str) -> bool {
    SECRET.is_match(text)
}
pub async fn run(
    session: &Session,
    profile: &Value,
    repo: &Path,
    action: &str,
    request: &Value,
) -> Result<Value> {
    if matches!(
        action,
        "recipe" | "propose" | "inspect" | "regressions" | "timeline"
    ) {
        return crate::maintenance::run(session, profile, repo, action, request).await;
    }
    if matches!(action, "patterns" | "draft-skill") {
        return crate::patterns::run(session, profile, repo, request).await;
    }
    if matches!(action, "stage-global" | "publish-global" | "forget") {
        return crate::publication::run(session, profile, repo, action, request).await;
    }
    if action == "expand" {
        return crate::brief::expand(session, profile, repo, request).await;
    }
    if action == "brief" {
        return crate::brief::retrieve(session, profile, repo, request).await;
    }
    let source = Source::new(profile, request)?;
    if matches!(action, "record" | "resolve-conflict") {
        return crate::record::write(session, profile, repo, &source, action, request).await;
    }
    let (rows, checksum) = source.load(session).await?;
    summarize(action, &source.key, &rows, &checksum, request)
}
pub async fn one(profile: &Value, repo: &Path, action: &str, request: &Value) -> Result<Value> {
    let session = Session::connect(profile).await?;
    let result = run(&session, profile, repo, action, request).await;
    session.close().await?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn note(row: &Value) -> String {
        format!("## one\nVisible\n\nReason\n\n<!-- amk:revision -->\n```json\n{row}\n```")
    }
    #[test]
    fn managed_sources_must_match_scope_visible_text_and_secret_filter() {
        let row = json!({"id":"one","text":"Visible","reason":"Reason","scope":"scope","key":"k","anchors":{}});
        let content = note(&row);
        assert!(records(&content, "scope", "k").is_ok());
        assert!(records(&content, "other", "k").is_err());
        assert!(records(&content, "scope", "other").is_err());
        assert!(records(&content.replacen("Visible", "Edited", 1), "scope", "k").is_err());
        assert!(records(&format!("{content}\npassword=test-fixture"), "scope", "k").is_err());
        assert!(records("plain Markdown", "scope", "k").is_err());
        assert!(!KEY.is_match("../sibling"));
        assert!(!KEY.is_match("key\n"));
    }
    #[test]
    fn comparison_checks_checksum_and_projects_ordered_evidence() -> Result<()> {
        let rows = [
            json!({"id":"a","text":"older","source":"first","kind":"decision"}),
            json!({"id":"b","text":"newer","source":"second","kind":"decision"}),
        ];
        let version = json!("version");
        let req = json!({"checksum":version,"revisions":["b","a"]});
        let result = summarize("compare", "k", &rows, &version, &req)?;
        assert_eq!(result["revisions"][0]["id"], "b");
        assert_eq!(result["revisions"][1]["text"], "older");
        assert!(result["revisions"][0].get("kind").is_none());
        assert_eq!(
            summarize("compare", "k", &rows, &json!("changed"), &req)?["status"],
            "stale"
        );
        assert!(summarize(
            "compare",
            "k",
            &rows,
            &version,
            &json!({"checksum":version,"revisions":["a","a"]})
        )
        .is_err());
        assert_eq!(
            summarize("review", "k", &rows, &version, &req)?["revisions"][0],
            json!({"id":"a","source":"first","kind":"decision"})
        );
        Ok(())
    }
}
