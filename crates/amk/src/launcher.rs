//! Installed CLI dispatch; paths are relative to the installed executable.
use crate::binding::{git, profile};
use clap::Parser;
use std::{
    io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
type Error = Box<dyn std::error::Error>;

fn worktree(repo: &Path) -> Result<PathBuf, Error> {
    profile(repo)?;
    Ok(git(repo, &["rev-parse", "--show-toplevel"])?)
}
pub fn dispatch(args: &[String], location: &Path) -> Result<(), Error> {
    let runtime = location.parent().ok_or("missing runtime directory")?;
    let mut repo = Path::new(".");
    let mut tail = args;
    if let [option, path, rest @ ..] = tail {
        if option == "--repo" {
            repo = Path::new(path);
            tail = rest;
        }
    }
    if let Some(path) = tail.first().and_then(|v| v.strip_prefix("--repo=")) {
        repo = Path::new(path);
        tail = &tail[1..];
    }
    let err: io::Error = match tail.split_first() {
        Some((action, rest))
            if matches!(
                action.as_str(),
                "record"
                    | "resolve-conflict"
                    | "review"
                    | "compare"
                    | "brief"
                    | "expand"
                    | "timeline"
                    | "regressions"
                    | "inspect"
                    | "recipe"
                    | "propose"
                    | "inventory"
                    | "patterns"
                    | "draft-skill"
                    | "stage-global"
                    | "publish-global"
                    | "forget"
            ) =>
        {
            if matches!(rest, [flag] if flag=="--help"||flag=="-h") {
                let usage = match action.as_str() {
                    "regressions" => "[--key KEY]",
                    "draft-skill" => "PIN",
                    "publish-global" => "DRAFT",
                    "inventory" | "inspect" | "patterns" => "",
                    _ => "< request.json",
                };
                println!("Usage: amk {action} {usage}");
                return Ok(());
            }
            let profile = profile(repo)?;
            let input = match (action.as_str(), rest) {
                ("regressions", []) | ("inspect", []) | ("inventory", []) | ("patterns", []) => {
                    serde_json::json!({})
                }
                ("regressions", [flag, key]) if flag == "--key" => serde_json::json!({"key":key}),
                ("draft-skill", [pin]) => serde_json::json!({"pin":pin}),
                ("publish-global", [draft]) => serde_json::json!({"draft":draft}),
                (_, []) => serde_json::from_reader(io::stdin().lock())?,
                _ => return Err("unexpected arguments".into()),
            };
            if action == "inventory" {
                println!("{}", crate::maintenance::inventory(&profile)?);
                return Ok(());
            }
            let tree = git(repo, &["rev-parse", "--show-toplevel"])?;
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            let result = rt.block_on(crate::revisions::one(&profile, &tree, action, &input))?;
            if let Some(text) = result.as_str() {
                println!("{text}")
            } else {
                println!("{result}")
            }
            return Ok(());
        }
        Some((action, rest)) if action == "backup" || action == "restore" => {
            println!("{}", crate::backup::run(repo, runtime, action, rest)?);
            return Ok(());
        }
        Some((action, rest)) if action == "doctor" => {
            crate::backend::DoctorOptions::parse_from(
                std::iter::once("doctor".to_owned()).chain(rest.iter().cloned()),
            );
            println!("{}", crate::backend::doctor(&profile(repo)?)?);
            return Ok(());
        }
        Some((action, rest)) if action == "bind" => {
            println!("{}", crate::binding::bind(repo, runtime, rest)?);
            return Ok(());
        }
        Some((action, rest)) if action == "client-profile" => {
            println!(
                "{}",
                crate::client_profile::generate(rest, repo, &profile(repo)?)?
            );
            return Ok(());
        }
        Some((action, rest)) if action == "mcp" => {
            let options = crate::mcp::Options::parse_from(
                std::iter::once("mcp".to_owned()).chain(rest.iter().cloned()),
            );
            crate::mcp::serve(runtime, worktree(repo)?, options.allow_hosted_handoff)?;
            return Ok(());
        }
        Some((action, rest)) if action == "pilot" => Command::new(runtime.join("amk-pilot"))
            .arg("--repo")
            .arg(worktree(repo)?)
            .args(rest)
            .exec(),
        Some((action, rest)) if action == "credentials" => {
            Command::new(runtime.join("amk-credentials"))
                .args(rest)
                .exec()
        }
        Some((action, rest)) if action == "web-handoff" || action == "correction-eval" => {
            let (rest, models) = if action == "correction-eval" {
                let [codex, copilot, rest @ ..] = rest else {
                    return Err(
                        "usage: amk correction-eval CODEX_MODEL COPILOT_MODEL [--profiles DIR]"
                            .into(),
                    );
                };
                (rest, Some((codex, copilot)))
            } else {
                (rest, None)
            };
            let (rest, opencode) = match rest {
                [flag, model, tail @ ..] if flag == "--opencode" && models.is_none() => {
                    (tail, Some(model))
                }
                _ => (rest, None),
            };
            let profiles = match rest {
                [] => std::env::var_os("XDG_CONFIG_HOME")
                    .map(PathBuf::from)
                    .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
                    .ok_or("missing home")?
                    .join("agent-memory-kit/field-trial-with-handoff"),
                [flag, path] if flag == "--profiles" => PathBuf::from(path),
                _ => return Err("usage: amk web-handoff [--profiles DIR]".into()),
            };
            let mut command = Command::new(runtime.join("amk-handoff"));
            command.arg("--web-profiles").arg(profiles);
            if let Some(model) = opencode {
                command.arg("--opencode-model").arg(model);
            }
            if let Some((codex, peer)) = models {
                let (flag, model) = peer
                    .strip_prefix("opencode:")
                    .map_or(("--copilot-model", peer.as_str()), |m| {
                        ("--opencode-model", m)
                    });
                command.args(["--correction-eval", "--codex-model", codex, flag, model]);
            }
            command.exec()
        }
        _ => {
            let usage="amk [--repo DIR] <backup|restore|bind|brief|record|review|compare|expand|timeline|resolve-conflict|regressions|inspect|inventory|forget|propose|recipe|patterns|draft-skill|stage-global|publish-global|doctor|client-profile|mcp|pilot|credentials|web-handoff|correction-eval>";
            if tail.is_empty() || matches!(tail[0].as_str(), "--help" | "-h") {
                println!("{usage}");
                return Ok(());
            }
            return Err(usage.into());
        }
    };
    Err(err.into())
}
