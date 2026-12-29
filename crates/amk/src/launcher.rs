//! Installed CLI dispatch; paths are relative to the installed executable.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
type Error = Box<dyn std::error::Error>;

fn worktree(repo: &Path) -> Result<PathBuf, Error> {
    let git = |args: &[&str]| -> Result<PathBuf, Error> {
        let out = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .output()?;
        if !out.status.success() {
            return Err("git repository unavailable".into());
        }
        Ok(PathBuf::from(
            std::str::from_utf8(&out.stdout)?.trim_end_matches('\n'),
        ))
    };
    let root = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?.canonicalize()?;
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or("missing configuration directory")?;
    let key = format!(
        "{:x}.json",
        Sha256::digest(root.as_os_str().as_encoded_bytes())
    );
    let profile: Value = serde_json::from_slice(&fs::read(
        config.join("agent-memory-kit/profiles").join(key),
    )?)?;
    if profile["root"].as_str() != root.to_str() {
        return Err("profile root mismatch".into());
    }
    git(&["rev-parse", "--show-toplevel"])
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
