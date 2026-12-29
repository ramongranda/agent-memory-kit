//! Installed CLI dispatch; paths are relative to the installed executable.
use crate::binding::{git, profile};
use clap::Parser;
use std::{
    fs, io,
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
                "record" | "resolve-conflict" | "review" | "compare" | "brief" | "expand"
            ) =>
        {
            let name = match action.as_str() {
                "record" => "amk record",
                "brief" => "amk brief",
                "expand" => "amk expand",
                "resolve-conflict" => "amk resolve-conflict",
                "review" => "amk review",
                _ => "amk compare",
            };
            clap::Command::new(name)
                .get_matches_from(std::iter::once(name).chain(rest.iter().map(String::as_str)));
            let input: serde_json::Value = serde_json::from_reader(io::stdin().lock())?;
            let profile = profile(repo)?;
            let tree = git(repo, &["rev-parse", "--show-toplevel"])?;
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            let result = rt.block_on(crate::revisions::one(&profile, &tree, action, &input))?;
            println!("{result}");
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
        _ => {
            let interpreter = fs::read_to_string(runtime.join("backend-interpreter"))?;
            Command::new(interpreter.trim_end())
                .arg(runtime.join("app.py"))
                .args(args)
                .exec()
        }
    };
    Err(err.into())
}
