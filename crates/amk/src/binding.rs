//! Repository profile discovery and exclusive binding.
use anyhow::{ensure, Context, Result};
use clap::Parser;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

pub fn executable(name: &str) -> Result<PathBuf> {
    let file = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|p| p.join(name))
        .find(|p| fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
        .with_context(|| format!("{name} unavailable"))?;
    Ok(std::path::absolute(file)?)
}
pub fn expand_home(path: &Path) -> Result<PathBuf> {
    match path.strip_prefix("~") {
        Ok(relative) => Ok(
            PathBuf::from(env::var_os("HOME").context("missing home directory")?).join(relative),
        ),
        Err(_) => Ok(path.into()),
    }
}
pub fn git(repo: &Path, args: &[&str]) -> Result<PathBuf> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()?;
    ensure!(out.status.success(), "git repository unavailable");
    Ok(PathBuf::from(
        std::str::from_utf8(&out.stdout)?.trim_end_matches('\n'),
    ))
}
struct Binding {
    root: PathBuf,
    config: PathBuf,
    path: PathBuf,
}
impl Binding {
    fn locate(repo: &Path) -> Result<Self> {
        let root = git(
            repo,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?
        .canonicalize()?;
        let config = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .context("missing configuration directory")?
            .join("agent-memory-kit");
        let key = format!(
            "{:x}.json",
            Sha256::digest(root.as_os_str().as_encoded_bytes())
        );
        let path = config.join("profiles").join(key);
        Ok(Self { root, config, path })
    }
}
pub fn profile(repo: &Path) -> Result<Value> {
    let b = Binding::locate(repo)?;
    let value: Value = serde_json::from_slice(&fs::read(b.path)?)?;
    ensure!(
        value["root"].as_str() == b.root.to_str(),
        "profile root mismatch"
    );
    Ok(value)
}
#[derive(Parser)]
#[command(name = "amk bind")]
struct Options {
    #[arg(long, default_value = "global")]
    project: String,
    #[arg(long)]
    scope: Option<Uuid>,
    #[arg(long)]
    ignore_worktree: bool,
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u8).range(1..=2))]
    graph_hops: u8,
    #[arg(long,default_value_t=14,value_parser=clap::value_parser!(u16).range(1..=365))]
    handoff_days: u16,
    #[arg(long)]
    graph: bool,
    #[arg(long)]
    share: Vec<String>,
    #[arg(long,default_value="text",value_parser=["text","hybrid"])]
    mode: String,
}
pub fn bind(repo: &Path, runtime: &Path, args: &[String]) -> Result<Value> {
    let args = Options::parse_from(std::iter::once("bind".to_owned()).chain(args.iter().cloned()));
    let (path, value) = prepare(repo, runtime, args)?;
    save(&path, &value)?;
    Ok(json!({"status":"bound","scope":value["scope"],"profile":path}))
}
pub(crate) fn restore_binding(
    repo: &Path,
    runtime: &Path,
    project: &str,
    scope: Uuid,
) -> Result<(PathBuf, Value)> {
    let args =
        Options::try_parse_from(["bind", "--project", project, "--scope", &scope.to_string()])?;
    prepare(repo, runtime, args)
}
fn prepare(repo: &Path, runtime: &Path, args: Options) -> Result<(PathBuf, Value)> {
    let b = Binding::locate(repo)?;
    let backend = executable("basic-memory")?;
    let resolver = std::path::absolute(
        env::var_os("AMK_RESOLVER")
            .map(PathBuf::from)
            .unwrap_or_else(|| runtime.join("amk-resolve")),
    )?;
    ensure!(resolver.is_file(), "install the temporal resolver first");
    let list = Command::new(&backend)
        .args(["project", "list", "--local", "--json"])
        .output()?;
    ensure!(list.status.success(), "cannot list local projects");
    let listing: Value = serde_json::from_slice(&list.stdout)?;
    let local = listing["projects"]
        .as_array()
        .context("missing project listing")?
        .iter()
        .find(|p| p["name"] == args.project)
        .and_then(|p| p["local_path"].as_str())
        .filter(|s| !s.is_empty())
        .context("local project unavailable")?;
    let vault = expand_home(Path::new(local))?.canonicalize()?;
    let scope = args.scope.unwrap_or_else(Uuid::new_v4).to_string();
    let value = json!({"project":args.project,"vault":vault,"root":b.root,"scope":scope,"state":b.config.join("state"),
        "backend":backend,"resolver":resolver,"mode":args.mode,"worktree_anchors":!args.ignore_worktree,
        "graph":args.graph,"graph_hops":args.graph_hops,"handoff_days":args.handoff_days,"shared_notes":args.share});
    Ok((b.path, value))
}
pub(crate) fn save(path: &Path, value: &Value) -> Result<()> {
    let parent = path.parent().context("missing profiles directory")?;
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(&serde_json::to_vec(&value)?)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(path)?;
    Ok(())
}
