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
