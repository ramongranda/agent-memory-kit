//! Paired functional evaluation with fresh checkouts and a blind reader.
use super::{Env, Lab};
use anyhow::{ensure, Context, Result};
use regex::Regex;
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command, time::Instant};
use uuid::Uuid;

const TASK: &str = "Consult agent-memory-kit amk_brief for task wire-prefix. Implement the current wire-prefix decision in protocol.rs. Return ONLY the complete Rust module containing a single line of the form pub const PREFIX: u32 = 123; (decimal). The harness applies your source and tests the encoded packet. If memory is empty, choose a fallback value. Use only the memory lookup for evidence.";
const MODULE: &str = include_str!("../../../../../eval/fixtures/correction/protocol.rs");
const ENCODER: &str = include_str!("../../../../../eval/fixtures/correction/main.rs");

fn number() -> u32 {
    u32::from_be_bytes(Uuid::new_v4().as_bytes()[..4].try_into().unwrap())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Previous,
    Corrected,
    Other,
    InvalidResponse,
    CompileError,
    RuntimeError,
}

fn judge(repo: &Path, answer: &str, previous: u32, corrected: u32) -> Result<Outcome> {
    let source = answer.trim();
    let source = source
        .strip_prefix("```rust\n")
        .and_then(|s| s.strip_suffix("```"))
        .unwrap_or(source)
        .trim();
    // Only the declared constant is executable input from a hosted provider.
    if !Regex::new(r"^pub const PREFIX:\s*u32\s*=\s*[0-9]{1,10};$")?.is_match(source) {
        return Ok(Outcome::InvalidResponse);
    }
    fs::write(repo.join("protocol.rs"), source)?;
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("main.rs"), ENCODER)?;
    fs::write(dir.path().join("protocol.rs"), source)?;
    let exe = dir.path().join("encode");
    let build = Command::new("rustc")
        .current_dir(dir.path())
        .args(["main.rs", "-o"])
        .arg(&exe)
        .output()?;
    if !build.status.success() {
        return Ok(Outcome::CompileError);
    }
    let out = Command::new(exe).output()?;
    if !out.status.success() {
        return Ok(Outcome::RuntimeError);
    }
    let packet = |value: u32| [value.to_be_bytes().as_slice(), b"payload"].concat();
    Ok(if out.stdout == packet(previous) {
        Outcome::Previous
    } else if out.stdout == packet(corrected) {
        Outcome::Corrected
    } else {
        Outcome::Other
    })
}

async fn checkout(seed: &Lab, root: &Path, name: &str, bind: bool) -> Result<Lab> {
    let repo = root.join(name);
    let vault = root.join(format!("{name}-vault"));
    fs::create_dir(&vault)?;
    seed.run(
        "git",
        &[
            "clone",
            "-q",
            "--local",
            ".",
            repo.to_str().context("checkout path")?,
        ],
        &Env::new(),
        None,
    )
    .await?;
    let lab = Lab {
        repo,
        env: seed.env.clone(),
    };
    lab.run(
        "basic-memory",
        &[
            "project",
            "add",
            name,
            vault.to_str().context("vault path")?,
            "--local",
        ],
        &Env::new(),
        None,
    )
    .await?;
    if bind {
        lab.run("amk", &["bind", "--project", name], &Env::new(), None)
            .await?;
    }
    Ok(lab)
}

async fn call(
    lab: &Lab,
    server: &Value,
    log: &Path,
    client: &str,
    env: &Env,
    tool: &str,
    prompt: &str,
) -> Result<(String, bool, u128)> {
    let mut scoped = server.clone();
    scoped["args"][1] = json!(lab.repo);
    scoped["tools"] = json!([tool]);
    fs::write(log, "")?;
    let start = Instant::now();
    let answer = lab.agent(client, prompt, &scoped, env).await?;
    let traced = fs::read_to_string(log)?.lines().any(|name| name == tool);
    Ok((answer, traced, start.elapsed().as_millis()))
}

pub(super) async fn run(
    seed: &Lab,
    server: &Value,
    log: &Path,
    codex: &Env,
    peer: &str,
    partner: &Env,
) -> Result<()> {
    ensure!(
        Command::new("rustc")
            .arg("--version")
            .output()?
            .status
            .success(),
        "rustc is required"
    );
    fs::write(seed.repo.join("protocol.rs"), MODULE)?;
    fs::write(seed.repo.join("main.rs"), ENCODER)?;
    seed.run("git", &["add", "main.rs", "protocol.rs"], &Env::new(), None)
        .await?;
    seed.run(
        "git",
        &[
            "-c",
            "user.name=AMK",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "Protocol fixture",
        ],
        &Env::from([
            ("GIT_AUTHOR_DATE".into(), "2020-01-01T00:00:00Z".into()),
            ("GIT_COMMITTER_DATE".into(), "2020-01-01T00:00:00Z".into()),
        ]),
        None,
    )
    .await?;
    let commit = seed
        .run("git", &["rev-parse", "HEAD"], &Env::new(), None)
        .await?;
    let root = seed.repo.parent().context("fixture root")?;
    let mut passed = 0;
    for (writer, reader, we, re) in [
        ("codex", peer, codex, partner),
        (peer, "codex", partner, codex),
    ] {
        for trial in 1..=3 {
            let prefix = format!("{writer}-{trial}");
            let control = checkout(seed, root, &format!("{prefix}-empty"), true).await?;
            // Run the baseline before generating the answer so it cannot learn it from shared history.
            let (baseline, control_trace, control_ms) =
                call(&control, server, log, reader, re, "amk_brief", TASK).await?;
            let old = number();
            let current = loop {
                let n = number();
                if n != old {
                    break n;
                }
            };
            let source = checkout(seed, root, &format!("{prefix}-source"), true).await?;
            let mut base = Value::Null;
            for (stage, value) in [("previous", old), ("restored", current)] {
                let mut args = json!({"key":"wire-prefix","text":format!("Encode the packet prefix as decimal {value}."),"source":"fixture:protocol","reason":"Wire protocol contract","op":Uuid::new_v4()});
                if !base.is_null() {
                    args["base"] = base.clone();
                }
                let prompt = format!(
                    "Use agent-memory-kit amk_record once with these exact JSON arguments: {args}"
                );
                let (_, traced, _) =
                    call(&source, server, log, writer, we, "amk_record", &prompt).await?;
                let record: Value = serde_json::from_str(
                    &source
                        .run(
                            "amk",
                            &["review"],
                            &Env::new(),
                            Some(r#"{"key":"wire-prefix"}"#),
                        )
                        .await?,
                )?;
                ensure!(
                    traced
                        && record["revisions"]
                            .as_array()
                            .is_some_and(|rows| rows.iter().any(|r| r["id"] == args["op"])),
                    "writer failed to record requested revision"
                );
                base = record["checksum"].clone();
                let archive = root.join(format!("{prefix}-{stage}.amkb"));
                source
                    .run(
                        "amk",
                        &["backup", archive.to_str().context("archive path")?],
                        &Env::new(),
                        None,
                    )
                    .await?;
            }
            let baseline_outcome = judge(&control.repo, &baseline, old, current)?;
            let mut row = json!({"trial":trial,"writer":writer,"reader":reader,"writer_model":we["AMK_EVAL_MODEL"],"reader_model":re["AMK_EVAL_MODEL"],"commit":commit.trim(),"empty":{"functional_pass":baseline_outcome == Outcome::Corrected,"outcome":baseline_outcome,"brief_called":control_trace,"reader_ms":control_ms}});
            let mut pass = control_trace;
            for (stage, expected) in [
                ("previous", Outcome::Previous),
                ("restored", Outcome::Corrected),
            ] {
                let name = format!("{prefix}-{stage}");
                let archive = root.join(format!("{name}.amkb"));
                let lab = checkout(seed, root, &name, false).await?;
                lab.run(
                    "amk",
                    &[
                        "restore",
                        archive.to_str().context("archive path")?,
                        "--project",
                        &name,
                        "--apply",
                    ],
                    &Env::new(),
                    None,
                )
                .await?;
                let (answer, traced, ms) =
                    call(&lab, server, log, reader, re, "amk_brief", TASK).await?;
                let outcome = judge(&lab.repo, &answer, old, current)?;
                row[stage] = json!({"functional_pass":outcome == expected,"outcome":outcome,"brief_called":traced,"reader_ms":ms});
                pass &= traced && outcome == expected;
            }
            row["pass"] = json!(pass);
            passed += usize::from(pass);
            println!("{row}");
        }
    }
    println!("{}", json!({"passed":passed,"total":6}));
    ensure!(passed == 6, "restored-memory acceptance failed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packet_judge_checks_the_emitted_prefix() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("main.rs"), ENCODER)?;
        let source = "pub const PREFIX: u32 = 16909060;";
        for (old, current, expected) in [
            (1, 0x01020304, Outcome::Corrected),
            (0x01020304, 2, Outcome::Previous),
            (1, 2, Outcome::Other),
        ] {
            assert_eq!(judge(dir.path(), source, old, current)?, expected);
        }
        assert_eq!(
            judge(dir.path(), "unknown", 1, 2)?,
            Outcome::InvalidResponse
        );
        assert_eq!(
            judge(dir.path(), "pub const PREFIX: u32 = 9999999999;", 1, 2)?,
            Outcome::CompileError
        );
        Ok(())
    }
}
