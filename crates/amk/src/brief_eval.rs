//! Debug-only transport for evaluating retrieval against instrumented or synthetic MCP responses.
use crate::backend::NoteReader;
use anyhow::{Context, Result};
use serde_json::{json, Map, Value};
use std::io::{self, Write};
use std::path::Path;
struct Bridge;
fn receive() -> Result<Value> {
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}
fn send(value: Value) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{value}")?;
    Ok(out.flush()?)
}
impl NoteReader for Bridge {
    async fn call(&self, name: &'static str, args: Map<String, Value>) -> Result<Value> {
        send(json!({"tool":name,"args":args}))?;
        receive()?
            .get("result")
            .cloned()
            .context("evaluation backend rejected call")
    }
}
pub fn run() -> Result<()> {
    let req = receive()?;
    let profile = &req["profile"];
    let repo = Path::new(
        profile["worktree"]
            .as_str()
            .context("missing evaluation worktree")?,
    );
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(crate::brief::retrieve(&Bridge, profile, repo, &req["args"]))?;
    send(json!({"result":result}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink, sync::Mutex};
    struct Search {
        path: std::path::PathBuf,
        vault: std::path::PathBuf,
        calls: Mutex<Vec<String>>,
        offline: bool,
    }
    impl NoteReader for Search {
        async fn call(&self, name: &'static str, args: Map<String, Value>) -> Result<Value> {
            self.calls.lock().unwrap().push(name.to_owned());
            if name == "bm_search" {
                if self.offline && args["mode"] == "hybrid" {
                    anyhow::bail!("offline semantic index")
                }
                return Ok(json!({"results":[{"file_path":self.path}]}));
            }
            assert_eq!(name, "bm_read");
            assert_eq!(args["identifier"], json!(self.path));
            Ok(
                json!({"content":fs::read_to_string(self.vault.join(&self.path))?,"checksum":"fixture"}),
            )
        }
    }
    #[tokio::test]
    async fn scoped_negative_search_and_semantic_fallback() -> Result<()> {
        let home = tempfile::tempdir()?;
        let vault = home.path();
        let scoped = vault
            .join("Projects")
            .join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(&scoped)?;
        let mut profile = json!({"project":"atlas-lab","scope":scoped.file_name().unwrap().to_str(),"vault":vault,"state":vault.join("state"),"mode":"text","worktree":vault});
        let foreign = vault.join("Projects/foreign/other.md");
        fs::create_dir_all(foreign.parent().unwrap())?;
        fs::write(&foreign, "<!-- amk:revision -->\n")?;
        symlink(&foreign, scoped.join("escape.md"))?;
        let mut reader = Search {
            path: foreign.strip_prefix(vault)?.into(),
            vault: vault.into(),
            calls: Default::default(),
            offline: false,
        };
        let historical = json!({"task":"needle","known_at":"2026-03-01T12:00:00Z"});
        let note = scoped.join("local.md");
        use crate::brief::retrieve;
        assert_eq!(
            retrieve(&reader, &profile, vault, &historical).await?["empty_reason"],
            "scope_empty"
        );
        fs::write(&note, "plain legacy text")?;
        assert_eq!(
            retrieve(&reader, &profile, vault, &historical).await?["empty_reason"],
            "no_match"
        );
        assert!(std::mem::take(reader.calls.get_mut().unwrap()).is_empty());
        assert_eq!(
            retrieve(&reader, &profile, vault, &json!({"task":"needle"})).await?["status"],
            "empty"
        );
        assert_eq!(
            std::mem::take(reader.calls.get_mut().unwrap()),
            ["bm_search"]
        );
        for body in [
            "<!-- amk:revision -->",
            "<!-- amk:recipe -->",
            &"x".repeat(524289),
        ] {
            fs::write(&note, body)?;
            assert_eq!(
                retrieve(&reader, &profile, vault, &historical).await?["items"],
                json!([])
            );
            assert_eq!(
                std::mem::take(reader.calls.get_mut().unwrap()),
                ["bm_search"]
            );
        }
        profile["mode"] = json!("hybrid");
        fs::remove_file(&note)?;
        assert_eq!(
            retrieve(&reader, &profile, vault, &historical).await?["empty_reason"],
            "scope_empty"
        );
        assert_eq!(
            std::mem::take(reader.calls.get_mut().unwrap()),
            ["bm_search"]
        );
        reader.path = note.strip_prefix(vault)?.into();
        reader.offline = true;
        fs::write(&note, "# Notes\n\nStraße selected.")?;
        let query = json!({"task":"STRASSE"});
        let packet = retrieve(&reader, &profile, vault, &query).await?;
        assert_eq!(
            std::mem::take(reader.calls.get_mut().unwrap()),
            ["bm_search", "bm_search", "bm_read"]
        );
        assert_eq!(packet["degraded"], json!(["semantic"]));
        assert_eq!(packet["items"][0]["line"], 3);
        assert_eq!(packet["items"][0]["text"], "Straße selected.");
        fs::write(&note, "password=fixture")?;
        assert_eq!(
            retrieve(&reader, &profile, vault, &query).await?["items"],
            json!([])
        );
        Ok(())
    }
}
