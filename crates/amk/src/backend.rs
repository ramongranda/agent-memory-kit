//! Check the bound local memory service using its public MCP contract.
use crate::binding::expand_home;
use anyhow::{ensure, Context, Result};
use rmcp::{model::CallToolRequestParams, transport::TokioChildProcess, ServiceExt};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path, time::Duration};
use tokio::{process::Command, time::timeout};
use uuid::Uuid;

#[derive(clap::Parser)]
#[command(name = "amk doctor", about = "Verify the bound local memory service")]
pub struct DoctorOptions {}

pub fn doctor(profile: &Value) -> Result<Value> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(check(profile))
}
pub(crate) fn verify_listing(listing: &Value, project: &str, vault: &Path) -> Result<()> {
    let entry = listing["projects"]
        .as_array()
        .context("missing project listing")?
        .iter()
        .find(|row| row["name"] == project)
        .context("bound project unavailable")?;
    let local = entry["local_path"]
        .as_str()
        .filter(|s| !s.is_empty())
        .context("local project unavailable")?;
    ensure!(
        (entry["sync"].is_null() || entry["sync"] == false)
            && expand_home(Path::new(local))?.canonicalize()? == vault.canonicalize()?,
        "local project binding changed or synchronization enabled"
    );
    Ok(())
}
pub struct Session {
    client: rmcp::service::RunningService<rmcp::RoleClient, ()>,
    project: String,
    tools: BTreeSet<String>,
}
impl Session {
    pub async fn connect(profile: &Value) -> Result<Self> {
        let backend = profile["backend"].as_str().context("missing backend")?;
        let project = profile["project"].as_str().context("missing project")?;
        let vault = Path::new(profile["vault"].as_str().context("missing vault")?);
        let listing = timeout(
            Duration::from_secs(30),
            Command::new(backend)
                .args(["project", "list", "--local", "--json"])
                .kill_on_drop(true)
                .output(),
        )
        .await??;
        ensure!(listing.status.success(), "cannot list bound projects");
        verify_listing(&serde_json::from_slice(&listing.stdout)?, project, vault)?;
        let mut command = Command::new(backend);
        command
            .args(["mcp", "--project", project])
            .env("HF_HUB_OFFLINE", "1")
            .env("BASIC_MEMORY_NO_PROMOS", "1")
            .env("BASIC_MEMORY_SEMANTIC_EMBEDDING_PROVIDER", "fastembed")
            .env("BASIC_MEMORY_CLOUD_MODE", "false");
        let session = ().serve(TokioChildProcess::new(command)?).await?;
        let tools: BTreeSet<_> = session
            .list_all_tools()
            .await?
            .into_iter()
            .map(|t| t.name.into_owned())
            .collect();
        for tool in [
            "bm_search",
            "bm_context",
            "bm_read",
            "bm_write",
            "bm_edit",
            "bm_delete",
        ] {
            ensure!(
                tools.contains(tool),
                "missing required Basic Memory capability"
            );
        }
        Ok(Self {
            client: session,
            project: project.into(),
            tools,
        })
    }
    pub async fn call(
        &self,
        name: &'static str,
        mut args: serde_json::Map<String, Value>,
    ) -> Result<Value> {
        args.insert("project".into(), json!(self.project));
        args.insert("output_format".into(), json!("json"));
        let result = self
            .client
            .call_tool(CallToolRequestParams::new(name).with_arguments(args))
            .await?;
        ensure!(result.is_error != Some(true), "memory operation rejected");
        let data = result.structured_content.context("missing memory result")?;
        let data = data.get("result").unwrap_or(&data);
        ensure!(
            data.is_object() && data.get("error").is_none_or(|v| v.is_null() || v == false),
            "memory operation unavailable"
        );
        Ok(data.clone())
    }
    pub async fn close(self) -> Result<()> {
        self.client.cancel().await?;
        Ok(())
    }
}
async fn check(profile: &Value) -> Result<Value> {
    let scope = Uuid::parse_str(profile["scope"].as_str().context("missing scope")?)?;
    let session = Session::connect(profile).await?;
    let args = json!({"query":"amk-healthcheck","mode":"text","path":format!("Projects/{scope}"),"page_size":1});
    session
        .call("bm_search", args.as_object().unwrap().clone())
        .await?;
    let report = json!({"status":"ok","scope":scope.to_string(),"project":session.project,"mode":profile["mode"],"capabilities":session.tools});
    session.close().await?;
    Ok(report)
}

pub(crate) trait NoteReader: Sync {
    fn call(
        &self,
        name: &'static str,
        args: serde_json::Map<String, Value>,
    ) -> impl std::future::Future<Output = Result<Value>> + Send;
}
impl NoteReader for Session {
    async fn call(
        &self,
        name: &'static str,
        args: serde_json::Map<String, Value>,
    ) -> Result<Value> {
        Session::call(self, name, args).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_same_local_vault_and_disabled_sync() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let other = tempfile::tempdir()?;
        for (path, sync, expected) in [
            (dir.path(), false, true),
            (other.path(), false, false),
            (dir.path(), true, false),
        ] {
            let listing = json!({"projects":[{"name":"global","local_path":path,"sync":sync}]});
            assert_eq!(
                verify_listing(&listing, "global", dir.path()).is_ok(),
                expected
            );
        }
        Ok(())
    }
}
