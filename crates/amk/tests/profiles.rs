use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    process::Command,
};

#[test]
fn create_bound_and_client_profiles_without_an_interpreter() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let repo = dir.join("repo");
    assert!(Command::new("git")
        .arg("init")
        .arg("-q")
        .arg(&repo)
        .status()
        .unwrap()
        .success());
    let bin = dir.join("bin");
    fs::create_dir(&bin).unwrap();
    let git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|path| path.join("git"))
        .find(|path| path.is_file())
        .unwrap();
    symlink(git, bin.join("git")).unwrap();
    let app = env!("CARGO_BIN_EXE_amk");
    symlink(app, bin.join("amk")).unwrap();
    let backend = bin.join("basic-memory");
    fs::write(&backend,"#!/bin/sh\n[ \"$*\" = 'project list --local --json' ] || exit 1\nprintf '%s\\n' \"$LISTING\"\n").unwrap();
    fs::set_permissions(&backend, fs::Permissions::from_mode(0o700)).unwrap();
    let listing = json!({"projects":[{"name":"global","local_path":dir}]}).to_string();
    let run = |args: &[&str]| {
        Command::new(app)
            .arg("--repo")
            .arg(&repo)
            .args(args)
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("LISTING", &listing)
            .env("AMK_RESOLVER", app)
            .env("PATH", &bin)
            .output()
            .unwrap()
    };
    let bound = run(&["bind", "--graph", "--share", "Global/Policy.md"]);
    assert!(
        bound.status.success(),
        "{}",
        String::from_utf8_lossy(&bound.stderr)
    );
    let bound: Value = serde_json::from_slice(&bound.stdout).unwrap();
    let profile: Value =
        serde_json::from_slice(&fs::read(bound["profile"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(profile["graph"], true);
    assert_eq!(profile["shared_notes"], json!(["Global/Policy.md"]));
    assert!(uuid::Uuid::parse_str(bound["scope"].as_str().unwrap()).is_ok());
    assert!(!run(&["bind"]).status.success());
    let target = dir.join("client profiles");
    let args = [
        "client-profile",
        target.to_str().unwrap(),
        "--allow-hosted-handoff",
    ];
    let result = run(&args);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!run(&args).status.success());
    let cfg: Value =
        serde_json::from_slice(&fs::read(target.join("copilot/mcp-config.json")).unwrap()).unwrap();
    let server = &cfg["mcpServers"]["agent-memory-kit"];
    assert_eq!(server["command"], json!(bin.join("amk")));
    assert_eq!(
        server["args"],
        json!(["--repo", repo, "mcp", "--allow-hosted-handoff"])
    );
    let codex = fs::read_to_string(target.join("codex/config.toml")).unwrap();
    assert!(codex.contains(&server["args"].to_string()));
}
