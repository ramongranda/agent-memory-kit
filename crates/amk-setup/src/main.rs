//! Merge client configuration without overwriting conflicting user settings.
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, Write},
    path::Path,
};
const BEGIN: &str = "<!-- BEGIN agent-memory-kit managed section -->";
const END: &str = "<!-- END agent-memory-kit managed section -->";
fn store(path: &Path, bytes: &[u8], backup: bool) -> Result<()> {
    let parent = path.parent().context("missing parent")?;
    fs::create_dir_all(parent)?;
    let target = if path.exists() {
        path.canonicalize()?
    } else {
        path.to_path_buf()
    };
    if backup && path.exists() {
        let mut name = path.as_os_str().to_os_string();
        name.push(".agent-memory-kit.bak");
        if !Path::new(&name).exists() {
            let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
            io::copy(&mut fs::File::open(path)?, &mut tmp)?;
            tmp.as_file()
                .set_permissions(fs::metadata(path)?.permissions())?;
            tmp.persist_noclobber(name)?;
        }
    }
    let mut tmp =
        tempfile::NamedTempFile::new_in(target.parent().context("missing target parent")?)?;
    tmp.write_all(bytes)?;
    if target.exists() {
        tmp.as_file()
            .set_permissions(fs::metadata(&target)?.permissions())?
    }
    tmp.as_file().sync_all()?;
    tmp.persist(&target)?;
    Ok(())
}
fn instructions(path: &Path, template: &str, project: &str) -> Result<()> {
    ensure!(
        project
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
            && project
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
        "invalid project name"
    );
    let block = fs::read_to_string(template)?
        .trim()
        .replace("{{project}}", project);
    ensure!(
        block.contains(BEGIN) && block.contains(END),
        "missing markers"
    );
    let original = if path.exists() {
        fs::read_to_string(path)?
    } else {
        String::new()
    };
    let (updated, backup) = match (original.find(BEGIN), original.find(END)) {
        (Some(a), Some(b)) if a < b => (
            format!("{}{block}{}", &original[..a], &original[b + END.len()..]),
            false,
        ),
        (None, None) => {
            let prefix = original.trim_end();
            (
                format!(
                    "{prefix}{}{block}\n",
                    if prefix.is_empty() { "" } else { "\n\n" }
                ),
                true,
            )
        }
        _ => bail!("incomplete managed block"),
    };
    if updated != original {
        store(path, updated.as_bytes(), backup)?
    }
    Ok(())
}
fn copilot(path: &Path, cmd: &str, project: &str, check: bool) -> Result<()> {
    let mut config = if path.exists() {
        serde_json::from_slice(&fs::read(path)?)?
    } else {
        json!({})
    };
    let obj = config
        .as_object_mut()
        .context("expected configuration object")?;
    let servers = obj
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .context("expected MCP server map")?;
    let expected = json!({"type":"stdio","command":cmd,"args":["mcp","--project",project],"env":{"BASIC_MEMORY_NO_PROMOS":"1"},"tools":["*"]});
    if let Some(v) = servers.get("basic-memory").filter(|v| !v.is_null()) {
        ensure!(
            matches!(
                v.get("type").unwrap_or(&json!("stdio")).as_str(),
                Some("stdio" | "local")
            ) && ["command", "args", "env"]
                .into_iter()
                .all(|k| v[k] == expected[k])
                && v.get("tools").is_none_or(|t| t == &expected["tools"]),
            "existing Basic Memory configuration differs"
        );
        return Ok(());
    }
    if !check {
        servers.insert("basic-memory".into(), expected);
        let mut data = serde_json::to_vec_pretty(&config)?;
        data.push(b'\n');
        store(path, &data, true)?
    }
    Ok(())
}
fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let parts: Vec<_> = args.iter().map(String::as_str).collect();
    match parts.as_slice() {
        ["instructions", path, template] => instructions(Path::new(path), template, "global"),
        ["instructions", path, template, "--project", name] => {
            instructions(Path::new(path), template, name)
        }
        ["copilot", path, cmd, name, rest @ ..] => {
            ensure!(rest.is_empty() || rest == ["--check"], "unexpected option");
            copilot(Path::new(path), cmd, name, !rest.is_empty())
        }
        ["codex", cmd, project] => {
            let data: Value = serde_json::from_reader(io::stdin().lock())?;
            let servers = data.as_array().context("invalid Codex listing")?;
            if let Some(v) = servers.iter().find(|v| v["name"] == "basic-memory") {
                let t = &v["transport"];
                ensure!(
                    v["enabled"] == true
                        && t["type"] == "stdio"
                        && t["command"] == *cmd
                        && t["args"] == json!(["mcp", "--project", project]),
                    "existing Codex configuration differs"
                );
                println!("configured")
            } else {
                println!("absent")
            }
            Ok(())
        }
        ["project", project, path] => {
            let data: Value = serde_json::from_reader(io::stdin().lock())?;
            let projects = data["projects"]
                .as_array()
                .context("invalid project list")?;
            let Some(v) = projects.iter().find(|v| v["name"] == *project) else {
                std::process::exit(3)
            };
            let actual = v["local_path"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| v["path"].as_str())
                .context("missing project location")?;
            let actual = if let Some(s) = actual.strip_prefix("~/") {
                Path::new(&env::var("HOME")?).join(s)
            } else {
                actual.into()
            };
            ensure!(
                actual.canonicalize()? == Path::new(path).canonicalize()?,
                "existing project points to another directory"
            );
            Ok(())
        }
        _ => bail!("expected project, codex, copilot or instructions"),
    }
}
fn main() -> Result<()> {
    run()
}
