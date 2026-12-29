//! Exercise native clients and carry a disposable test vault between installations.
#[path = "lab/acceptance.rs"]
mod acceptance;
#[path = "lab/bench.rs"]
mod bench;
#[path = "lab/heldout.rs"]
mod heldout;
#[path = "lab/runtime.rs"]
mod runtime;
use anyhow::{bail, ensure, Context, Result};
use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, process::Command};
#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    Heldout(heldout::Options),
    Signals {
        #[arg(long)]
        out: PathBuf,
    },
    RepoPilot {
        #[arg(long)]
        out: PathBuf,
    },
    Runtime,
    Mcp {
        action: Option<String>,
    },
    Timeline {
        scope: String,
    },
    Patterns,
    Publication,
    Registration,
    Probe {
        #[arg(long, default_value = "atlas-lab")]
        project: String,
    },
    Seed {
        bundle: PathBuf,
    },
    Restore {
        bundle: PathBuf,
    },
}
const SCOPE: &str = "549f0d26-39e1-4abd-a29f-362ca1132f08";
struct Fixture {
    home: tempfile::TempDir,
    repo: PathBuf,
    vault: PathBuf,
}
impl Fixture {
    async fn new(project: &str) -> Result<Self> {
        let home = tempfile::Builder::new().prefix("amk-fixture-").tempdir()?;
        let repo = home.path().join("repo");
        let vault = home.path().join("vault");
        fs::create_dir(&repo)?;
        fs::create_dir(&vault)?;
        let lab = Self { home, repo, vault };
        lab.run("git", &["init", "-q"], None, None).await?;
        lab.run(
            "basic-memory",
            &[
                "project",
                "add",
                project,
                lab.vault.to_str().context("invalid vault")?,
                "--local",
            ],
            None,
            None,
        )
        .await?;
        Ok(lab)
    }
    fn command(&self, program: &str) -> Result<Command> {
        let mut command = Command::new(program);
        command
            .current_dir(&self.repo)
            .env_clear()
            .env("PATH", env::var_os("PATH").context("missing PATH")?)
            .env("HOME", self.home.path())
            .env("LANG", "C.UTF-8")
            .env("HF_HUB_OFFLINE", "1")
            .env("BASIC_MEMORY_NO_PROMOS", "1");
        Ok(command)
    }

    async fn run(
        &self,
        program: &str,
        args: &[&str],
        profile: Option<(&str, &str)>,
        input: Option<Value>,
    ) -> Result<String> {
        let mut command = self.command(program)?;
        command
            .args(args)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some((k, v)) = profile {
            command.env(k, v);
        }
        let mut child = command
            .spawn()
            .with_context(|| format!("spawn {program} in {}", self.repo.display()))?;
        let output = tokio::time::timeout(Duration::from_secs(100), async {
            if let Some(value) = input {
                child
                    .stdin
                    .take()
                    .context("missing pipe")?
                    .write_all(value.to_string().as_bytes())
                    .await?;
            }
            Ok::<_, anyhow::Error>(child.wait_with_output().await?)
        })
        .await??;
        ensure!(
            output.status.success(),
            "fixture command failed: {program}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(String::from_utf8(output.stdout)?)
    }
    async fn amk(&self, args: &[&str], input: Value) -> Result<Value> {
        Ok(serde_json::from_str(
            &self.run("amk", args, None, Some(input)).await?,
        )?)
    }
}
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    ensure!(
        from.is_dir() && !from.is_symlink(),
        "invalid fixture directory"
    );
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &dest)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), dest)?;
        } else {
            bail!("unexpected fixture entry")
        }
    }
    Ok(())
}
async fn probe(lab: &Fixture, project: &str) -> Result<()> {
    use rmcp::{model::CallToolRequestParams, transport::TokioChildProcess, ServiceExt};
    let identifier = "Projects/atlas/Decision.md";
    let marker = "atlas-fixture-compat";
    for write in [true, false] {
        let mut command = Command::new("basic-memory");
        command
            .args(["mcp", "--project", project])
            .current_dir(&lab.repo)
            .env_clear()
            .env("PATH", env::var_os("PATH").context("missing PATH")?)
            .env("HOME", lab.home.path())
            .env("LANG", "C.UTF-8")
            .env("HF_HUB_OFFLINE", "1")
            .env("BASIC_MEMORY_NO_PROMOS", "1");
        let session = ().serve(TokioChildProcess::new(command)?).await?;
        let calls = if write {
            vec![(
                "bm_write",
                json!({"identifier":identifier,"content":format!("# Decision\n\n{marker}"),"overwrite":false}),
            )]
        } else {
            vec![
                ("bm_search", json!({"query":"Decision","mode":"text"})),
                ("bm_read", json!({"identifier":identifier})),
                ("bm_context", json!({"identifier":identifier,"depth":1})),
            ]
        };
        for (name, mut args) in calls {
            args["project"] = json!(project);
            args["output_format"] = json!("json");
            let reply = session
                .call_tool(
                    CallToolRequestParams::new(name)
                        .with_arguments(args.as_object().unwrap().clone()),
                )
                .await?;
            ensure!(reply.is_error != Some(true), "probe call failed: {name}");
            let data = reply.structured_content.context("missing result")?;
            let value = data.get("result").unwrap_or(&data);
            if name == "bm_read" {
                ensure!(
                    value["content"]
                        .as_str()
                        .is_some_and(|s| s.contains(marker))
                        && value["checksum"].as_str().is_some_and(|s| !s.is_empty()),
                    "missing read evidence"
                );
            }
            if name == "bm_search" {
                ensure!(
                    value.to_string().contains(marker),
                    "missing search evidence"
                );
            }
        }
        session.cancel().await?;
    }
    println!(
        "{}",
        json!({"project":project,"cross_session_recall":"pass","mode":"text"})
    );
    Ok(())
}

async fn exercise(action: Action) -> Result<()> {
    match &action {
        Action::Mcp { action } => return acceptance::mcp(action.as_deref()).await,
        Action::Timeline { scope } => return acceptance::timeline(scope).await,
        _ => {}
    }
    let project = match &action {
        Action::Probe { project } => project.as_str(),
        Action::RepoPilot { .. } => "pilot",
        _ => "atlas-lab",
    };
    ensure!(
        regex::Regex::new(r"^[A-Za-z0-9][A-Za-z0-9_-]*\z")?.is_match(project),
        "invalid project"
    );
    let mut lab = Fixture::new(project).await?;
    match action {
        Action::Signals { out } => return bench::signals(&lab, &out).await,
        Action::RepoPilot { out } => return bench::repo_pilot(&mut lab, &out).await,
        Action::Heldout(o) => return heldout::replay(&lab, o).await,
        Action::Runtime => return runtime::exercise(&mut lab).await,
        Action::Patterns => return acceptance::patterns(&lab).await,
        Action::Publication => return acceptance::publication(&mut lab).await,
        _ => {}
    }
    if matches!(action, Action::Probe { .. }) {
        return tokio::time::timeout(Duration::from_secs(90), probe(&lab, project)).await?;
    }
    if let Action::Registration = action {
        lab.amk(&["bind", "--project", "atlas-lab"], Value::Null)
            .await?;
        let dir = lab.home.path().join("profiles");
        let profiles = lab
            .amk(&["client-profile", dir.to_str().unwrap()], Value::Null)
            .await?;
        for (client, variable, args) in [
            ("codex", "CODEX_HOME", vec!["mcp", "list", "--json"]),
            ("copilot", "COPILOT_HOME", vec!["mcp", "list"]),
        ] {
            if !env::split_paths(&env::var_os("PATH").unwrap_or_default())
                .any(|p| p.join(client).is_file())
            {
                println!("{client} not_run");
                continue;
            }
            let out = lab
                .run(
                    client,
                    &args,
                    Some((
                        variable,
                        profiles[client].as_str().context("missing profile")?,
                    )),
                    None,
                )
                .await?;
            ensure!(out.contains("agent-memory-kit"), "profile not recognized");
            println!("{client} profile recognized");
        }
        return Ok(());
    }
    let state = lab.home.path().join(".config/agent-memory-kit/state");
    if let Action::Restore { bundle } = &action {
        copy_tree(&bundle.join("vault"), &lab.vault)?;
        copy_tree(&bundle.join("state"), &state)?;
        lab.run(
            "basic-memory",
            &["reindex", "--search", "--project", "atlas-lab"],
            None,
            None,
        )
        .await?;
    }
    lab.amk(
        &["bind", "--project", "atlas-lab", "--scope", SCOPE],
        Value::Null,
    )
    .await?;
    match action {
        Action::Seed { bundle } => {
            let mut result = Value::Null;
            for (key, text) in [
                ("export-header", "Atlas-Portability"),
                ("obsolete", "Old-Atlas"),
            ] {
                result=lab.amk(&["record"],json!({"key":key,"text":text,"reason":"transfer fixture","source":format!("fixture:{key}"),"op":uuid::Uuid::new_v4()})).await?;
                ensure!(result["status"] == "created", "fixture write failed")
            }
            let old_path = format!("Projects/{SCOPE}/obsolete.md");
            let old = fs::read(lab.vault.join(&old_path))?;
            ensure!(
                lab.amk(
                    &["forget"],
                    json!({"key":"obsolete","checksum":result["checksum"],"apply":true})
                )
                .await?["status"]
                    == "deleted",
                "fixture purge failed"
            );
            fs::DirBuilder::new().mode(0o700).create(&bundle)?;
            copy_tree(&lab.vault, &bundle.join("vault"))?;
            fs::write(bundle.join("vault").join(old_path), old)?;
            fs::create_dir(bundle.join("state"))?;
            let marker = format!(
                "forgotten-{:x}",
                Sha256::digest(format!("{SCOPE}/obsolete").as_bytes())
            );
            fs::copy(state.join(&marker), bundle.join("state").join(marker))?;
            println!("PASS seed {SCOPE}");
        }
        Action::Restore { .. } => {
            ensure!(
                lab.amk(&["brief"], json!({"task":"export-header"})).await?["items"][0]["text"]
                    == "Atlas-Portability",
                "restored evidence missing"
            );
            ensure!(
                lab.amk(&["brief"], json!({"task":"obsolete"})).await?["items"] == json!([]),
                "forgotten evidence visible"
            );
            println!("PASS restore {SCOPE}");
        }
        Action::Mcp { .. }
        | Action::Timeline { .. }
        | Action::Signals { .. }
        | Action::RepoPilot { .. }
        | Action::Heldout(_)
        | Action::Runtime
        | Action::Patterns
        | Action::Publication
        | Action::Registration
        | Action::Probe { .. } => {
            unreachable!()
        }
    }
    Ok(())
}
fn main() -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(exercise(Cli::parse().action))
}
