//! MCP transport and tool authorization for the installed stdio server.
use anyhow::{anyhow, ensure, Context, Result};
use rmcp::transport::{async_rw::AsyncRwTransport, Transport};
use rmcp::{model::*, service::RequestContext, ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{process::Command, sync::Mutex};

const LOCAL_LIMIT: Duration = Duration::from_secs(30);
const HOSTED_LIMIT: Duration = Duration::from_secs(30 * 60);

// The credential broker starts a handoff which can itself launch several clients.
// Keep the group leader unreaped while its descendants still hold output pipes.
struct Helper(tokio::process::Child);
impl Drop for Helper {
    fn drop(&mut self) {
        use rustix::process::{kill_process_group, Pid, Signal};
        if let Some(pid) = self.0.id().and_then(|id| Pid::from_raw(id as i32)) {
            let _ = kill_process_group(pid, Signal::KILL);
        }
    }
}

async fn helper_output(
    cmd: &mut Command,
    limit: Duration,
    label: &str,
) -> Result<std::process::Output> {
    use std::process::{Output, Stdio};
    use tokio::io::AsyncReadExt;
    let mut child = Helper(
        cmd.process_group(0)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?,
    );
    let mut out = child.0.stdout.take().context("missing stdout")?;
    let mut err = child.0.stderr.take().context("missing stderr")?;
    tokio::time::timeout(limit, async {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        tokio::try_join!(out.read_to_end(&mut stdout), err.read_to_end(&mut stderr))?;
        let status = child.0.wait().await?;
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    })
    .await
    .with_context(|| format!("{label} timed out after {} seconds", limit.as_secs()))?
}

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
        cmd.arg("--repo").arg(&self.repo).arg(name);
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
        let out = helper_output(&mut cmd, LOCAL_LIMIT, "pilot").await?;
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
        let out = helper_output(
            Command::new(broker).arg("status"),
            LOCAL_LIMIT,
            "credential status",
        )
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
            let repo = self.repo.clone();
            let current =
                tokio::task::spawn_blocking(move || crate::binding::profile(&repo)).await?;
            if slot.as_ref().is_some_and(|(profile, session)| {
                current.as_ref().ok() != Some(profile) || session.is_closed()
            }) {
                if let Some((_, session)) = slot.take() {
                    session.close().await?;
                }
            }
            let profile = current?;
            if slot.is_none() {
                let session = crate::backend::Session::connect(&profile).await?;
                *slot = Some((profile, session));
            }
            // Borrow across the await so validation errors and cancellation preserve a healthy client.
            let (profile, session) = slot.as_ref().context("missing memory session")?;
            return crate::revisions::run(session, profile, &self.repo, action, &args).await;
        }
        if let Some(action) = name.strip_prefix("amk_pilot_") {
            return self.pilot(action, &args).await;
        }
        if name == "amk_request_access" {
            return self.access(&args["operation"]).await;
        }
        if name == "amk_run_hosted_handoff" {
            ensure!(self.hosted, "hosted execution disabled");
            let out = helper_output(
                Command::new(self.runtime.join("amk-credentials")).args(["run", "hosted-handoff"]),
                HOSTED_LIMIT,
                "hosted handoff",
            )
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
// Some clients probe the newer stateless protocol before opening a stateful session.
// Reply on the same connection so those clients can negotiate with the SDK.
struct NegotiatingTransport<T> {
    inner: T,
    initializing: bool,
}
impl<T: Transport<RoleServer>> Transport<RoleServer> for NegotiatingTransport<T> {
    type Error = T::Error;
    fn send(
        &mut self,
        message: ServerJsonRpcMessage,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send + 'static {
        self.inner.send(message)
    }
    async fn receive(&mut self) -> Option<ClientJsonRpcMessage> {
        loop {
            let message = self.inner.receive().await?;
            if self.initializing {
                if let JsonRpcMessage::Request(req) = &message {
                    if matches!(&req.request, ClientRequest::CustomRequest(method) if method.method=="server/discover")
                    {
                        let error =
                            ErrorData::new(ErrorCode::METHOD_NOT_FOUND, "Method not found", None);
                        self.inner
                            .send(ServerJsonRpcMessage::error(error, Some(req.id.clone())))
                            .await
                            .ok()?;
                        continue;
                    }
                }
                self.initializing = false;
            }
            return Some(message);
        }
    }
    async fn close(&mut self) -> Result<(), Self::Error> {
        self.inner.close().await
    }
}
pub fn serve(runtime: &Path, repo: PathBuf, hosted: bool) -> Result<()> {
    let server = Arc::new(Server::new(runtime, repo, hosted)?);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let (input, output) = rmcp::transport::stdio();
            let transport = NegotiatingTransport {
                inner: AsyncRwTransport::new_server(input, output),
                initializing: true,
            };
            let result = match server.clone().serve(transport).await {
                Ok(session) => session
                    .waiting()
                    .await
                    .map(|_| ())
                    .map_err(anyhow::Error::from),
                Err(rmcp::service::ServerInitializeError::ConnectionClosed(_)) => Ok(()),
                Err(error) => Err(error.into()),
            };
            if let Some((_, session)) = server.revisions.lock().await.take() {
                session.close().await?;
            }
            result
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn helper_timeout_stops_descendants_and_keeps_stdio_private() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut cmd = Command::new("sh");
        cmd.current_dir(temp.path())
            .arg("-c")
            .arg("echo private >&2; (sleep 0.6; touch leaked) & echo started > ready; wait");
        let error = helper_output(&mut cmd, Duration::from_millis(300), "fixture")
            .await
            .unwrap_err();
        assert!(temp.path().join("ready").exists());
        assert!(error.to_string().contains("timed out"));
        assert!(!error.to_string().contains("private"));
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!temp.path().join("leaked").exists());
        let output = helper_output(
            Command::new("sh").args(["-c", "echo ok; echo detail >&2; exit 7"]),
            LOCAL_LIMIT,
            "fixture",
        )
        .await?;
        assert_eq!(output.status.code(), Some(7));
        assert_eq!(output.stdout, b"ok\n");
        assert_eq!(output.stderr, b"detail\n");
        Ok(())
    }

    #[tokio::test]
    async fn discovery_probe_then_initialize() -> Result<()> {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let (client, server) = tokio::io::duplex(8192);
        let (input, output) = tokio::io::split(server);
        let mut transport = NegotiatingTransport {
            inner: AsyncRwTransport::new_server(input, output),
            initializing: true,
        };
        let receive = tokio::spawn(async move { transport.receive().await });
        let (input, mut output) = tokio::io::split(client);
        let mut lines = BufReader::new(input).lines();
        output
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":\"probe\",\"method\":\"server/discover\"}\n")
            .await?;
        let reply: Value = serde_json::from_str(
            &lines
                .next_line()
                .await?
                .context("missing discovery response")?,
        )?;
        assert_eq!(reply["error"]["code"], -32601);
        assert_eq!(reply["id"], "probe");
        let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"release","version":"1"}}});
        output.write_all(format!("{init}\n").as_bytes()).await?;
        let message = serde_json::to_value(receive.await?.context("missing SDK request")?)?;
        assert_eq!(message["method"], "initialize");
        assert_eq!(message["id"], 1);
        Ok(())
    }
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
