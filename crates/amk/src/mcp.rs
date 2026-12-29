//! MCP transport and tool authorization for the installed stdio server.
use anyhow::{anyhow, ensure, Context, Result};
use rmcp::{model::*, service::RequestContext, ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::{process::Command, sync::Mutex};

#[derive(clap::Parser)]
#[command(name = "amk mcp", about = "Serve the bound repository over MCP stdio")]
pub struct Options {
    #[arg(long)]
    pub allow_hosted_handoff: bool,
}

struct Definition {
    tool: Tool,
    schema: jsonschema::Validator,
}
struct Server {
    runtime: PathBuf,
    repo: PathBuf,
    hosted: bool,
    definitions: Vec<Definition>,
    revisions: Mutex<Option<(Value, crate::backend::Session)>>,
}

impl Server {
    fn new(runtime: &Path, repo: PathBuf, hosted: bool) -> Result<Self> {
        let tools: Vec<Tool> = serde_json::from_str(include_str!("mcp-tools.json"))?;
        let definitions = tools
            .into_iter()
            .filter(|t| hosted || t.name != "amk_run_hosted_handoff")
            .map(|tool| {
                let schema =
                    jsonschema::validator_for(&Value::Object((*tool.input_schema).clone()))
                        .map_err(|_| anyhow!("invalid bundled tool schema"))?;
                Ok(Definition { tool, schema })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            runtime: runtime.into(),
            repo,
            hosted,
            definitions,
            revisions: Mutex::new(None),
        })
    }
    async fn pilot(&self, name: &str, a: &Value) -> Result<Value> {
        let mut cmd = Command::new(self.runtime.join("amk-pilot"));
        cmd.kill_on_drop(true)
            .arg("--repo")
            .arg(&self.repo)
            .arg(name);
        if name == "log" {
            cmd.arg(a["outcome"].as_str().context("missing outcome")?)
                .arg(a["event_id"].as_str().context("missing event ID")?);
        }
        for key in [
            "period",
            "before",
            "limit",
            "expected_period",
            "empty_reason",
            "writer",
            "reader",
        ] {
            if let Some(value) = a.get(key).filter(|v| !v.is_null()) {
                cmd.arg(format!("--{}", key.replace('_', "-"))).arg(
                    value
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| value.to_string()),
                );
            }
        }
        let out = cmd.output().await?;
        ensure!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Ok(serde_json::from_slice(&out.stdout)?)
    }
    async fn access(&self, operation: &Value) -> Result<Value> {
        if operation != "hosted-handoff" {
            return Ok(json!({"status":"unsupported"}));
        }
        let broker = self.runtime.join("amk-credentials");
        if !broker.is_file() {
            return Ok(json!({"status":"broker_unavailable"}));
        }
        let out = Command::new(broker)
            .arg("status")
            .kill_on_drop(true)
            .output()
            .await?;
        if !out.status.success() {
            return Ok(
                json!({"status":"keyring_unavailable","action":"Check or unlock the desktop keyring."}),
            );
        }
        let text = std::str::from_utf8(&out.stdout)?;
        let providers: std::collections::HashMap<_, _> = text
            .lines()
            .filter_map(|line| line.split_once(": "))
            .collect();
        let missing: Vec<_> = ["openai", "copilot"]
            .into_iter()
            .filter(|p| providers.get(p) == Some(&"missing"))
            .map(|p| format!("amk credentials enroll {p}"))
            .collect();
        if !missing.is_empty() {
            return Ok(json!({"status":"enrollment_required","commands":missing}));
        }
        if ["openai", "copilot"]
            .iter()
            .any(|p| providers.get(p) != Some(&"configured"))
        {
            return Ok(json!({"status":"keyring_locked"}));
        }
        Ok(json!({"status":"ready","mcp_execution_enabled":self.hosted}))
    }
    async fn execute(&self, name: &str, args: Value) -> Result<Value> {
        let revision_action = match name {
            "amk_compare" => Some("compare"),
            "amk_brief" => Some("brief"),
            "amk_timeline" => Some("timeline"),
            "amk_regressions" => Some("regressions"),
            "amk_review_recipe" => Some("recipe"),
            "amk_read_passage" | "amk_expand" => Some("expand"),
            "amk_resolve_conflict" => Some("resolve-conflict"),
            "amk_patterns" => Some("patterns"),
            "amk_record" => Some("record"),
            _ => None,
        };
        if let Some(action) = revision_action {
            let mut slot = self.revisions.lock().await;
            let (profile, session) = match slot.take() {
                Some(pair) => pair,
                None => {
                    let profile = crate::binding::profile(&self.repo)?;
                    let session = crate::backend::Session::connect(&profile).await?;
                    (profile, session)
                }
            };
            let result =
                crate::revisions::run(&session, &profile, &self.repo, action, &args).await?;
            *slot = Some((profile, session));
            return Ok(result);
        }
        if let Some(action) = name.strip_prefix("amk_pilot_") {
            return self.pilot(action, &args).await;
        }
        if name == "amk_request_access" {
            return self.access(&args["operation"]).await;
        }
        if name == "amk_run_hosted_handoff" {
            ensure!(self.hosted, "hosted execution disabled");
            let out = Command::new(self.runtime.join("amk-credentials"))
                .args(["run", "hosted-handoff"])
                .kill_on_drop(true)
                .output()
                .await?;
            let text = std::str::from_utf8(&out.stdout)?;
            let passed: Vec<_> = ["codex to copilot", "copilot to codex"]
                .into_iter()
                .filter(|dir| {
                    text.lines()
                        .any(|line| line.strip_prefix("pass: ") == Some(*dir))
                })
                .collect();
            return Ok(
                json!({"status":if out.status.success() && passed.len()==2{"pass"}else{"incomplete"},"passed":passed}),
            );
        }
        Err(anyhow!("unknown memory operation"))
    }
}
impl ServerHandler for Server {
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(
            Implementation::new("Agent Memory Kit", env!("CARGO_PKG_VERSION")),
        )
    }
    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(
            self.definitions.iter().map(|d| d.tool.clone()).collect(),
        ))
    }
    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.definitions
            .iter()
            .find(|d| d.tool.name == name)
            .map(|d| d.tool.clone())
    }
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let def = self
            .definitions
            .iter()
            .find(|d| d.tool.name == request.name)
            .ok_or_else(|| ErrorData::invalid_params("unknown tool", None))?;
        let args = Value::Object(request.arguments.unwrap_or_default());
        if !def.schema.is_valid(&args) {
            return Ok(CallToolResult::error(vec![Content::text(
                "invalid tool arguments",
            )]));
        }
        Ok(match self.execute(&request.name, args).await {
            Ok(value) => CallToolResult::structured(value),
            Err(error) => CallToolResult::error(vec![Content::text(error.to_string())]),
        })
    }
}
pub fn serve(runtime: &Path, repo: PathBuf, hosted: bool) -> Result<()> {
    let server = Arc::new(Server::new(runtime, repo, hosted)?);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            match server.clone().serve(rmcp::transport::stdio()).await {
                Ok(session) => {
                    session.waiting().await?;
                }
                Err(rmcp::service::ServerInitializeError::ConnectionClosed(_)) => {}
                Err(error) => return Err(error.into()),
            }
            if let Some((_, session)) = server.revisions.lock().await.take() {
                session.close().await?;
            }
            Ok(())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_and_gate_are_independent_of_the_memory_backend() -> Result<()> {
        let missing = Path::new("/nonexistent-amk-test-runtime");
        let standard = Server::new(missing, missing.into(), false)?;
        let hosted = Server::new(missing, missing.into(), true)?;
        assert_eq!(standard.definitions.len(), 14);
        assert!(standard.get_tool("amk_run_hosted_handoff").is_none());
        assert!(hosted.get_tool("amk_run_hosted_handoff").is_some());
        let schema = &standard
            .definitions
            .iter()
            .find(|d| d.tool.name == "amk_pilot_log")
            .unwrap()
            .schema;
        assert!(schema.is_valid(&json!({"outcome":"reused","event_id":"4bcc9ee6-24bf-4c28-89a8-ec6f07905f5c","expected_period":1})));
        assert!(
            !schema.is_valid(&json!({"outcome":"reused","event_id":"anything","repo":"/other"}))
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(async {
            assert!(standard
                .execute("amk_run_hosted_handoff", json!({}))
                .await
                .is_err());
            assert_eq!(
                standard.access(&json!("hosted-handoff")).await?,
                json!({"status":"broker_unavailable"})
            );
            assert!(standard.revisions.lock().await.is_none());
            anyhow::Ok(())
        })
    }
}
