//! Inspect local client catalogs without starting an inference session.
use amk_setup::{catalog, destinations, sync};
use anyhow::{bail, ensure, Context, Result};
use clap::Parser;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    io::{Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
};
async fn codex() -> Result<BTreeSet<String>> {
    let mut child = Command::new("codex")
        .arg("app-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut input = child.stdin.take().context("missing stdin")?;
    let mut lines = BufReader::new(child.stdout.take().context("missing stdout")?).lines();
    for event in [
        json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"skill_check","version":"1"}}}),
        json!({"method":"initialized","params":{}}),
        json!({"id":2,"method":"skills/list","params":{"cwds":[std::env::current_dir()?],"forceReload":true}}),
    ] {
        input.write_all(format!("{event}\n").as_bytes()).await?;
        input.flush().await?;
        if event.get("id").is_none() {
            continue;
        }
        loop {
            let msg: Value =
                serde_json::from_str(&lines.next_line().await?.context("Codex disconnected")?)?;
            if msg["id"] != event["id"] {
                continue;
            }
            ensure!(msg.get("error").is_none(), "Codex request rejected");
            if msg["id"] == 2 {
                let found = msg["result"]["data"][0]["skills"]
                    .as_array()
                    .context("missing skill catalog")?
                    .iter()
                    .filter(|s| s["enabled"] != false)
                    .filter_map(|s| s["name"].as_str().map(str::to_owned))
                    .collect();
                child.kill().await?;
                return Ok(found);
            }
            break;
        }
    }
    bail!("missing catalog")
}
async fn discover(client: &str) -> Result<BTreeSet<String>> {
    match client {
        "codex" => codex().await,
        "opencode" => {
            let mut file = tempfile::tempfile()?;
            let status = Command::new("opencode")
                .args(["debug", "skill", "--pure"])
                .stdout(file.try_clone()?)
                .kill_on_drop(true)
                .status()
                .await?;
            ensure!(status.success(), "OpenCode discovery failed");
            file.seek(SeekFrom::Start(0))?;
            let rows: Vec<Value> = serde_json::from_reader(file)?;
            Ok(rows
                .iter()
                .filter_map(|s| s["name"].as_str().map(str::to_owned))
                .collect())
        }
        "copilot" => {
            let out = Command::new("copilot")
                .args(["skill", "list"])
                .kill_on_drop(true)
                .output()
                .await?;
            ensure!(out.status.success(), "Copilot discovery failed");
            let re = regex::Regex::new(r"(?m)^\s*((?:skyvektor|amk)-[a-z-]+)\s+-")?;
            Ok(re
                .captures_iter(std::str::from_utf8(&out.stdout)?)
                .map(|m| m[1].to_owned())
                .collect())
        }
        _ => bail!("unsupported client"),
    }
}
#[derive(Parser)]
struct Args {
    client: String,
    #[arg(long)]
    skyvektor: Option<PathBuf>,
}
fn main() -> Result<()> {
    let a = Args::parse();
    let mut pack = catalog(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), "amk")?;
    if let Some(sky) = a.skyvektor {
        pack.extend(catalog(&sky, "skyvektor")?)
    }
    let dest = destinations()?
        .remove(&a.client)
        .context("unknown client")?;
    sync(&pack, &[dest], "check")?;
    if a.client == "claude" {
        println!("Claude profile files verified. Runtime discovery untested.");
        return Ok(());
    }
    let found = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(30), discover(&a.client)).await
        })??;
    let missing: Vec<_> = pack
        .keys()
        .filter(|k| !found.contains(*k))
        .cloned()
        .collect();
    ensure!(missing.is_empty(), "Missing skills: {}", missing.join(", "));
    println!("{} discovered {} skills", a.client, pack.len());
    Ok(())
}
