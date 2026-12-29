//! Exercise the public commands across different Git common dirs and XDG homes.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Output},
};
struct Machine {
    root: PathBuf,
    repo: PathBuf,
    vault: PathBuf,
}
impl Machine {
    fn new(base: &Path, name: &str) -> Self {
        let root = base.join(name);
        let repo = root.join(format!("{name}-checkout"));
        let vault = root.join("vault");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&vault).unwrap();
        assert!(Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .status()
            .unwrap()
            .success());
        let stub = root.join("basic-memory");
        fs::write(&stub,"#!/bin/sh\ncase \"$1\" in\nproject) cat \"$HOME/listing\";;\nreindex) touch \"$HOME/indexed\";;\n*) exit 1;;\nesac\n").unwrap();
        fs::set_permissions(stub, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            root.join("listing"),
            json!({"projects":[{"name":"lab","local_path":vault,"sync":false}]}).to_string(),
        )
        .unwrap();
        Self { root, repo, vault }
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_amk"))
            .args(args)
            .current_dir(&self.repo)
            .env("HOME", &self.root)
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("PATH", format!("{}:/usr/bin:/bin", self.root.display()))
            .env("AMK_RESOLVER", env!("CARGO_BIN_EXE_amk"))
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn put(&self, name: &str, body: &str) {
        let p = self.vault.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }
}
#[test]
fn portable_merge_preflight_and_retry() {
    let temp = tempfile::tempdir().unwrap();
    let src = Machine::new(temp.path(), "source");
    let dst = Machine::new(temp.path(), "dest");
    let scope = "53af7373-c3f6-4115-91ed-aa980af65890";
    src.ok(&["bind", "--project", "lab", "--scope", scope]);
    let state = src.root.join("config/agent-memory-kit/state");
    fs::create_dir_all(&state).unwrap();
    let marker = format!("forgotten-{:x}", Sha256::digest(format!("{scope}/gone")));
    fs::write(state.join(&marker), "").unwrap();
    let active = format!("Projects/{scope}/active.md");
    let gone = format!("Projects/{scope}/gone.md");
    src.put(&active, "Keep this choice");
    src.put(&gone, "obsolete-secret-fixture");
    src.put(".obsidian/config.md", "private-fixture");
    symlink(
        src.vault.join(".obsidian/config.md"),
        src.vault.join("linked.md"),
    )
    .unwrap();
    src.put("Global/keep.md", "Shared note");
    let file = temp.path().join("vault.amkb");
    let archive = file.to_str().unwrap();
    src.put("bad.md", "password=redaction-test");
    assert!(!src.run(&["backup", archive]).status.success());
    assert!(!file.exists());
    fs::remove_file(src.vault.join("bad.md")).unwrap();
    let saved = src.ok(&["backup", archive]);
    assert_eq!(saved["notes"], 2);
    assert!(!src.run(&["backup", archive]).status.success());
    let bytes = fs::read(&file).unwrap();
    let body = std::str::from_utf8(&bytes).unwrap();
    assert!(
        !body.contains("private-fixture")
            && !body.contains("obsolete-secret-fixture")
            && !body.contains(temp.path().to_str().unwrap())
    );
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let corrupt = temp.path().join("damaged");
    let mut changed = bytes;
    changed.push(b' ');
    fs::write(&corrupt, changed).unwrap();
    assert!(!dst
        .run(&["restore", corrupt.to_str().unwrap(), "--apply"])
        .status
        .success());
    let preview = dst.ok(&["restore", archive]);
    assert_eq!(preview["status"], "preview");
    assert!(!dst.root.join("config").exists());
    dst.put("Global/keep.md", "different");
    dst.put(&gone, "stale at destination");
    let blocked = dst.ok(&["restore", archive]);
    assert_eq!(blocked["conflicts"], json!(["Global/keep.md", gone]));
    assert!(!dst.run(&["restore", archive, "--apply"]).status.success());
    assert!(!dst.vault.join(&active).exists());
    fs::remove_file(dst.vault.join("Global/keep.md")).unwrap();
    fs::remove_file(dst.vault.join(&gone)).unwrap();
    symlink(&src.vault, dst.vault.join("escape")).unwrap();
    let outside = dst.vault.join("Global");
    fs::remove_dir(&outside).unwrap();
    symlink(&src.root, &outside).unwrap();
    assert!(!dst.run(&["restore", archive, "--apply"]).status.success());
    assert!(!src.root.join("keep.md").exists());
    fs::remove_file(outside).unwrap();
    assert_eq!(dst.ok(&["restore", archive, "--apply"])["scope"], scope);
    assert!(dst.root.join("indexed").exists());
    assert!(dst
        .root
        .join("config/agent-memory-kit/state")
        .join(marker)
        .exists());
    assert_eq!(
        fs::read_to_string(dst.vault.join(active)).unwrap(),
        "Keep this choice"
    );
    assert!(!dst.vault.join(gone).exists());
    assert_eq!(dst.ok(&["restore", archive, "--apply"])["new_files"], 0);
}
