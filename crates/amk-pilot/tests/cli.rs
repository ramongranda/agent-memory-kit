use serde_json::Value;
use std::{
    path::Path,
    process::{Command, Output},
};
use tempfile::tempdir;

fn run(state: &Path, repo: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_amk-pilot"))
        .arg("--repo")
        .arg(repo)
        .args(args)
        .env("XDG_STATE_HOME", state)
        .output()
        .unwrap()
}
fn success(out: Output) -> Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
#[test]
fn separate_repositories_and_empty_journal() {
    let tmp = tempdir().unwrap();
    let state = tmp.path().join("state");
    let repos = [tmp.path().join("first"), tmp.path().join("second")];
    for repo in &repos {
        assert!(Command::new("git")
            .args(["init", "-q"])
            .arg(repo)
            .status()
            .unwrap()
            .success());
    }
    assert_eq!(
        success(run(&state, &repos[0], &["history"]))["status"],
        "not-started"
    );
    for limit in ["0", "101"] {
        assert!(!run(&state, &repos[0], &["history", "--limit", limit])
            .status
            .success());
    }
    assert!(!state.exists());
    success(run(&state, &repos[0], &["start"]));
    let event = "00000000-0000-4000-8000-000000000001";
    for args in [
        vec!["log", "no-match", event, "--writer", "codex"],
        vec!["log", "reused", event, "--empty-reason", "budget"],
        vec!["log", "reused", "bad-uuid"],
    ] {
        assert!(!run(&state, &repos[0], &args).status.success());
    }
    assert_eq!(
        success(run(&state, &repos[0], &["log", "no-match", event]))["empty_reasons"]["unknown"],
        1
    );
    assert_eq!(
        success(run(&state, &repos[1], &["start"]))["observations"],
        0
    );
}
