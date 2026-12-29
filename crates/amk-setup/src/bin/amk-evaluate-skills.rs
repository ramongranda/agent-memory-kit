//! Evaluate client selection and activation with explicitly requested synthetic trials.
use amk_setup::{
    catalog, destinations,
    suite::{self, probes, Cases},
    sync, Pack,
};
use anyhow::{ensure, Context, Result};
use clap::{Args, Parser, Subcommand};
use regex::Regex;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Command,
};
const INSTRUCTION:&str="Clasificación sintética. Devuelve solo el nombre de la skill instalada más específica de Agent Memory Kit o SkyVektor para esta petición, o none si ninguna corresponde. No uses herramientas ni ejecutes la petición. Petición: ";
#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    Selection {
        #[arg(long)]
        skyvektor: Option<PathBuf>,
        #[arg(long)]
        live_codex: bool,
        #[arg(long)]
        with_descriptions: bool,
    },
    Trial(Trial),
}
#[derive(Args)]
struct Trial {
    #[arg(long,value_parser=["codex","copilot","opencode"])]
    live: String,
    #[arg(long, conflicts_with = "expect_model")]
    model: Option<String>,
    #[arg(long)]
    expect_model: Option<String>,
    #[arg(long)]
    baseline: Option<PathBuf>,
    #[arg(long)]
    skyvektor: PathBuf,
}
fn reviewed(sky: Option<&Path>) -> Result<(Pack, Cases)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut pack = catalog(&root, "amk")?;
    let mut cases = suite::cases(&root, "amk", &pack)?;
    if let Some(sky) = sky {
        let extra = catalog(sky, "skyvektor")?;
        cases.extend(suite::cases(sky, "skyvektor", &extra)?);
        pack.extend(extra);
    }
    Ok((pack, cases))
}
fn check(pack: &Pack, client: &str) -> Result<()> {
    sync(
        pack,
        &[destinations()?.remove(client).context("unknown client")?],
        "check",
    )?;
    Ok(())
}
fn events(raw: &str) -> Result<Vec<Value>> {
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| Ok(serde_json::from_str(l)?))
        .collect()
}
fn choice(raw: &str) -> Result<String> {
    let mut messages = vec![];
    let mut complete = false;
    for e in events(raw)? {
        let kind = e["type"].as_str().context("missing type")?;
        if matches!(kind, "turn.failed" | "error") {
            return Ok("failed".into());
        }
        if kind == "turn.completed" {
            complete = true
        }
        if kind.starts_with("item.") {
            let item = &e["item"];
            if !matches!(item["type"].as_str(), Some("agent_message" | "reasoning")) {
                return Ok("tool_attempt".into());
            }
            if kind == "item.completed" && item["type"] == "agent_message" {
                messages.push(
                    item["text"]
                        .as_str()
                        .context("missing text")?
                        .trim()
                        .to_owned(),
                );
            }
        }
    }
    Ok(if complete && messages.len() == 1 {
        messages.remove(0)
    } else {
        "invalid".into()
    })
}
async fn selection(pack: &Pack, cases: &Cases, live: bool, desc: bool) -> Result<(Value, bool)> {
    let hash = suite::fingerprint(&json!([
        cases,
        INSTRUCTION,
        suite::hashes(pack).into_iter().collect::<Vec<_>>()
    ]));
    if !live {
        return Ok((
            json!({"mode":"validate","cases":cases.len(),"digest":hash}),
            true,
        ));
    }
    check(pack, "codex")?;
    let mut rows = vec![];
    for (key, prompt, expected) in cases {
        let work = tempfile::tempdir()?;
        let mut cmd = Command::new("codex");
        cmd.current_dir(work.path())
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .args([
                "exec",
                "--ephemeral",
                "--ignore-user-config",
                "--no-subagents",
            ]);
        if desc {
            cmd.args(["--disable", "omit_skill_descriptions"]);
        }
        cmd.args([
            "--disable",
            "shell_tool",
            "--disable",
            "unified_exec",
            "--sandbox",
            "read-only",
            "--skip-git-repo-check",
            "--json",
            "-c",
            "model_reasoning_effort=\"low\"",
        ])
        .arg(format!("{INSTRUCTION}{prompt}"));
        let mut label = match tokio::time::timeout(Duration::from_secs(60), cmd.output()).await {
            Ok(Ok(out)) if out.status.success() => std::str::from_utf8(&out.stdout)
                .ok()
                .and_then(|s| choice(s).ok())
                .unwrap_or_else(|| "failed".into()),
            _ => "failed".into(),
        };
        if !pack.contains_key(&label)
            && !matches!(
                label.as_str(),
                "none" | "failed" | "tool_attempt" | "invalid"
            )
        {
            label = "invalid".into()
        }
        rows.push(json!({"id":key,"selected":label,"expected":expected,"passed":&label==expected}));
        if matches!(label.as_str(), "failed" | "tool_attempt") {
            break;
        }
    }
    let passed = rows.iter().filter(|r| r["passed"] == true).count();
    Ok((
        json!({"mode":"codex_selection","with_descriptions":desc,"digest":hash,"planned":cases.len(),"passed":passed,"rows":rows}),
        passed == cases.len(),
    ))
}
#[derive(Default)]
struct Observation {
    loaded: BTreeSet<String>,
    models: BTreeSet<Option<String>>,
    answer: String,
}
fn observe(client: &str, raw: &str, expected: Option<&str>) -> Result<Observation> {
    let mut out = Observation::default();
    let mut pending = BTreeMap::new();
    let path = Regex::new(r"(?:^|/)((?:amk|skyvektor)-[a-z-]+)/SKILL[.]md\b")?;
    let reader = Regex::new(r"\b(cat|head|sed|less|tail|bat|more)\b")?;
    for e in events(raw)? {
        let kind = e["type"].as_str().unwrap_or("");
        let d = &e["data"];
        let item = &e["item"];
        let part = &e["part"];
        match (client, kind) {
            ("codex", "item.completed") if item["type"] == "agent_message" => {
                out.answer = item["text"].as_str().context("missing message")?.into()
            }
            ("codex", "item.completed")
                if item["type"] == "command_execution" && item["exit_code"] == 0 =>
            {
                let cmd = item["command"].as_str().context("missing command")?;
                if reader.is_match(cmd) {
                    for m in path.captures_iter(cmd) {
                        let name = &m[1];
                        if item["aggregated_output"]
                            .as_str()
                            .unwrap_or("")
                            .lines()
                            .any(|l| l == format!("name: {name}"))
                        {
                            out.loaded.insert(name.into());
                        }
                    }
                }
            }
            ("copilot", "model.call_start") => {
                out.models.insert(d["model"].as_str().map(str::to_string));
            }
            ("copilot", "tool.execution_start") if d["toolName"] == "skill" => {
                pending.insert(
                    d["toolCallId"]
                        .as_str()
                        .context("missing call id")?
                        .to_owned(),
                    d["arguments"]["skill"]
                        .as_str()
                        .context("missing skill")?
                        .to_owned(),
                );
            }
            ("copilot", "tool.execution_complete") if d["success"] == true => {
                if let Some(name) = pending.remove(d["toolCallId"].as_str().unwrap_or("")) {
                    out.loaded.insert(name);
                }
            }
            ("copilot", "assistant.message") => {
                if let Some(s) = d["content"].as_str().filter(|s| !s.is_empty()) {
                    out.answer = s.into();
                }
            }
            ("opencode", "text") => out.answer += part["text"].as_str().context("missing text")?,
            ("opencode", "tool_use")
                if part["tool"] == "skill" && part["state"]["status"] == "completed" =>
            {
                out.loaded.insert(
                    part["state"]["input"]["name"]
                        .as_str()
                        .context("missing skill")?
                        .into(),
                );
            }
            _ => (),
        }
    }
    if let Some(model) = expected {
        ensure!(
            out.models == [Some(model.into())].into(),
            "inconsistent model"
        )
    }
    Ok(out)
}
async fn output(mut cmd: Command, opencode: bool) -> std::result::Result<String, &'static str> {
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(if opencode {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let mut child = cmd.spawn().map_err(|_| "client_error")?;
    let mut stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take();
    let read_out = async {
        let mut buf = String::new();
        stdout
            .read_to_string(&mut buf)
            .await
            .map_err(|_| "invalid_response")?;
        Ok(buf)
    };
    let read_err = async {
        if let Some(stderr) = stderr {
            let mut lines = BufReader::new(stderr).lines();
            while let Some(line) = lines.next_line().await.map_err(|_| "client_error")? {
                if line.contains("level=ERROR")
                    && line.contains("AI_APICallError: Free usage limit reached")
                {
                    return Err("quota_exhausted");
                }
            }
        }
        Ok(())
    };
    let run = async {
        let (out, (), status) = tokio::try_join!(read_out, read_err, async {
            child.wait().await.map_err(|_| "client_error")
        })?;
        if !status.success() {
            return Err("client_error");
        }
        Ok(out)
    };
    tokio::time::timeout(Duration::from_secs(90), run)
        .await
        .map_err(|_| "timeout")?
}
async fn invoke(
    t: &Trial,
    pack: &Pack,
    prompt: &str,
    select: bool,
) -> std::result::Result<Observation, &'static str> {
    let work = tempfile::tempdir().map_err(|_| "client_error")?;
    let mut cmd = Command::new(&t.live);
    cmd.current_dir(work.path());
    match t.live.as_str() {
        "codex" => {
            cmd.arg("exec");
            if let Some(m) = &t.model {
                cmd.args(["--model", m]);
            }
            cmd.args([
                "--ephemeral",
                "--ignore-user-config",
                "--no-subagents",
                "--disable",
                "omit_skill_descriptions",
                "--sandbox",
                "read-only",
                "--skip-git-repo-check",
                "--json",
                "--effort",
                "low",
                prompt,
            ]);
        }
        "copilot" => {
            cmd.arg("--disable-builtin-mcps");
            if let Some(m) = &t.model {
                cmd.args(["--model", m]);
            }
            cmd.args([
                "--disable-mcp-server",
                "basic-memory",
                "--no-custom-instructions",
                "--no-ask-user",
                "--sync-session=off",
                "--available-tools",
                "skill",
                "--allow-tool",
                "skill",
                "--output-format",
                "json",
                "-p",
                prompt,
            ]);
        }
        "opencode" => {
            cmd.env_clear()
                .env("HOME", work.path())
                .env("PATH", env::var_os("PATH").ok_or("client_error")?)
                .env("LANG", "C.UTF-8");
            for (k, sub) in [
                ("XDG_CONFIG_HOME", ".config"),
                ("XDG_DATA_HOME", ".local/share"),
                ("XDG_CACHE_HOME", ".cache"),
                ("XDG_STATE_HOME", ".state"),
            ] {
                cmd.env(k, work.path().join(sub));
            }
            cmd.env(
                "OPENCODE_CONFIG_CONTENT",
                json!({"permission":{"*":"deny","skill":if select{"deny"}else{"allow"}}})
                    .to_string(),
            );
            sync(
                pack,
                &[work.path().join(".config/opencode/skills")],
                "install",
            )
            .map_err(|_| "client_error")?;
            cmd.args([
                "run",
                "--print-logs",
                "--pure",
                "--format",
                "json",
                "-m",
                t.model.as_deref().ok_or("client_error")?,
                prompt,
            ]);
        }
        _ => return Err("client_error"),
    }
    let raw = output(cmd, t.live == "opencode").await?;
    let expected = if t.live == "copilot" {
        t.expect_model.as_deref().or(t.model.as_deref())
    } else {
        None
    };
    observe(&t.live, &raw, expected).map_err(|_| "invalid_response")
}
fn outcomes(v: &Value) -> Result<BTreeMap<(String, String, String), bool>> {
    ensure!(v["status"] == "complete", "incomplete trial");
    let mut out = BTreeMap::new();
    for section in ["selection", "probes"] {
        let rows = v[section].as_array().context("missing rows")?;
        ensure!(!rows.is_empty(), "empty trial");
        for row in rows {
            let id = row["id"].as_str().context("missing case id")?;
            let expected = row["expected"].as_str().context("missing expected")?;
            let ok = if section == "selection" {
                row["selected"] == expected
            } else {
                ensure!(row["response"] == true, "missing response");
                row["activation_match"] == true && row["marker"] == true
            };
            ensure!(
                out.insert((section.into(), id.into(), expected.into()), ok)
                    .is_none(),
                "duplicate case"
            );
        }
    }
    Ok(out)
}
fn compare(left: &Value, right: &Value) -> Result<Value> {
    ensure!(
        ["client", "model", "suite", "routing"]
            .iter()
            .all(|k| left[*k] == right[*k]),
        "incomparable metadata"
    );
    let a = outcomes(left)?;
    let b = outcomes(right)?;
    let x = left["skills"].as_object().context("missing skills")?;
    let y = right["skills"].as_object().context("missing skills")?;
    ensure!(
        a.keys().eq(b.keys()) && x.keys().eq(y.keys()),
        "different cases"
    );
    let changed: Vec<_> = x.keys().filter(|k| x[*k] != y[*k]).collect();
    let (mut gains, mut losses) = (vec![], vec![]);
    for (k, v) in &a {
        if *v != b[k] {
            if b[k] {
                gains.push(&k.1)
            } else {
                losses.push(&k.1)
            }
        }
    }
    gains.sort();
    losses.sort();
    Ok(
        json!({"changed":changed,"before":a.values().filter(|v|**v).count(),"after":b.values().filter(|v|**v).count(),"total":a.len(),"gains":gains,"regressions":losses,"verdict":if !losses.is_empty(){"regression"}else if !gains.is_empty(){"improved"}else{"unchanged"}}),
    )
}
async fn trial(t: &Trial, pack: &Pack, cases: &Cases) -> Result<(Value, bool)> {
    ensure!(
        t.expect_model.is_none() || t.live == "copilot",
        "--expect-model requires Copilot"
    );
    ensure!(
        t.live != "opencode" || t.model.is_some(),
        "choose an available OpenCode model"
    );
    check(pack, &t.live)?;
    let mut ordered = cases.clone();
    ordered.sort_by(|a, b| a.1.cmp(&b.1));
    let prompt=format!("Clasifica estas solicitudes sin ejecutar herramientas. Devuelve únicamente un array JSON de nombres de skills de AMK o SkyVektor en orden, o none para las que no correspondan. [{}]",ordered.iter().map(|r|json!(r.1).to_string()).collect::<Vec<_>>().join(", "));
    let mut report = json!({"client":t.live,"model":t.model.as_ref().or(t.expect_model.as_ref()).map_or("client-default",String::as_str),"suite":suite::digest(cases),"skills":suite::hashes(pack),"status":"unavailable"});
    let mut routing = vec![];
    let mut record = |res: std::result::Result<Observation, &'static str>| match res {
        Ok(out) => {
            if t.live == "copilot" {
                routing.push(if out.models.contains(&None) {
                    vec![]
                } else {
                    out.models.iter().flatten().cloned().collect::<Vec<_>>()
                });
            }
            (out, None)
        }
        Err(reason) => (Observation::default(), Some(reason)),
    };
    let (initial, err) = record(invoke(t, pack, &prompt, true).await);
    if let Some(reason) = err {
        report["reason"] = json!(reason)
    }
    if !initial.answer.is_empty() {
        let answer = initial.answer.trim();
        let cleaned = answer.strip_prefix("```json").unwrap_or(answer);
        let cleaned = cleaned.strip_suffix("```").unwrap_or(cleaned);
        let labels = serde_json::from_str::<Vec<Value>>(cleaned).unwrap_or_default();
        let mut selection = vec![];
        for (i, (id, _, expected)) in ordered.iter().enumerate() {
            let label = if initial.loaded.is_empty() && labels.len() == ordered.len() {
                labels[i]
                    .as_str()
                    .filter(|s| *s == "none" || pack.contains_key(*s))
                    .unwrap_or("invalid")
            } else {
                "invalid"
            };
            selection.push(
                json!({"id":id,"selected":label,"expected":expected,"passed":label==expected}),
            );
        }
        report["selection"] = json!(selection);
        let mut results = vec![];
        for (id, prompt, expected, marker) in probes() {
            let q=format!("{prompt} Responde brevemente. Solo explica el procedimiento, sin tocar el escritorio ni los datos del proyecto.");
            let (out, err) = record(invoke(t, pack, &q, false).await);
            if let Some(reason) = err {
                report["reason"] = json!(reason)
            }
            let observed: Vec<_> = out
                .loaded
                .iter()
                .filter(|s| pack.contains_key(*s))
                .collect();
            let matched = if expected == "none" {
                out.loaded.is_empty()
            } else {
                out.loaded.len() == 1 && out.loaded.contains(&expected)
            };
            let response = !out.answer.is_empty();
            results.push(json!({"id":id,"expected":expected,"observed":observed,"response":response,"activation_match":response&&matched,"marker":out.answer.replace("amk_compare","amk compare").contains(&marker)}));
            if !response {
                break;
            }
        }
        report["status"] = json!(if results.len() == probes().len()
            && results.iter().all(|r| r["response"] == true)
        {
            "complete"
        } else {
            "incomplete"
        });
        report["probes"] = json!(results);
    }
    if t.live == "copilot" {
        report["routing"] = json!(suite::fingerprint(&json!(routing)));
        if report["status"] == "complete"
            && (routing.len() != probes().len() + 1 || routing.iter().any(Vec::is_empty))
        {
            report["status"] = json!("incomplete");
        }
    }
    if let Some(path) = &t.baseline {
        let result =
            (|| -> Result<Value> { compare(&serde_json::from_slice(&fs::read(path)?)?, &report) })(
            );
        report["comparison"] = result.unwrap_or_else(|_| json!({"verdict":"incomparable"}));
    }
    let ok = report["status"] == "complete"
        && !matches!(
            report["comparison"]["verdict"].as_str(),
            Some("regression" | "incomparable")
        )
        && report["selection"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["passed"] == true)
        && report["probes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["activation_match"] == true && r["marker"] == true);
    Ok((report, ok))
}
fn main() -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (report, ok) = match Cli::parse().action {
        Action::Selection {
            skyvektor,
            live_codex,
            with_descriptions,
        } => {
            let (p, c) = reviewed(skyvektor.as_deref())?;
            rt.block_on(selection(&p, &c, live_codex, with_descriptions))?
        }
        Action::Trial(t) => {
            let (p, c) = reviewed(Some(&t.skyvektor))?;
            rt.block_on(trial(&t, &p, &c))?
        }
    };
    println!("{report}");
    if !ok {
        std::process::exit(1)
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verified_event_matching_and_redaction() -> Result<()> {
        let raw = |v: &[Value]| {
            v.iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        };
        let msg =
            json!({"type":"item.completed","item":{"type":"agent_message","text":"amk-history"}});
        let done = json!({"type":"turn.completed"});
        assert_eq!(choice(&raw(&[msg.clone(), done.clone()]))?, "amk-history");
        assert_eq!(choice(&msg.to_string())?, "invalid");
        assert_eq!(
            choice(&raw(&[
                json!({"type":"item.started","item":{"type":"command_execution"}}),
                msg,
                done
            ]))?,
            "tool_attempt"
        );
        let mut e = json!({"type":"item.completed","item":{"type":"command_execution","command":"cat /skills/amk-history/SKILL.md","exit_code":0,"aggregated_output":"---\nname: amk-history\n---"}});
        assert!(observe("codex", &e.to_string(), None)?
            .loaded
            .contains("amk-history"));
        e["item"]["exit_code"] = json!(1);
        assert!(observe("codex", &e.to_string(), None)?.loaded.is_empty());
        e["item"]["exit_code"] = json!(0);
        e["item"]["aggregated_output"] = json!("");
        assert!(observe("codex", &e.to_string(), None)?.loaded.is_empty());
        let start = json!({"type":"tool.execution_start","data":{"toolName":"skill","toolCallId":"a","arguments":{"skill":"amk-guide"}}});
        let mut end =
            json!({"type":"tool.execution_complete","data":{"toolCallId":"b","success":true}});
        assert!(
            observe("copilot", &raw(&[start.clone(), end.clone()]), None)?
                .loaded
                .is_empty()
        );
        end["data"]["toolCallId"] = json!("a");
        assert!(observe("copilot", &raw(&[start, end]), None)?
            .loaded
            .contains("amk-guide"));
        let model = json!({"type":"model.call_start","data":{"model":"chosen"}});
        assert!(observe("copilot", &model.to_string(), Some("chosen")).is_ok());
        assert!(observe("copilot", &model.to_string(), Some("other")).is_err());
        assert!(observe("copilot", "", Some("chosen")).is_err());
        let mut event = json!({"type":"tool_use","part":{"tool":"skill","state":{"status":"error","input":{"name":"amk-guide"}}}});
        assert!(observe("opencode", &event.to_string(), None)?
            .loaded
            .is_empty());
        event["part"]["state"]["status"] = json!("completed");
        assert!(observe("opencode", &event.to_string(), None)?
            .loaded
            .contains("amk-guide"));
        Ok(())
    }
    #[test]
    fn any_regression_vetoes_aggregate_gains() -> Result<()> {
        let before = json!({"client":"codex","model":"test","suite":"v1","skills":{"amk-guide":"old"},"status":"complete","selection":[{"id":"route","expected":"amk-guide","selected":"none"}],"probes":[{"id":"negative","expected":"none","response":true,"marker":true,"activation_match":true}]});
        let mut after = before.clone();
        after["skills"]["amk-guide"] = json!("new");
        assert_eq!(compare(&before, &after)?["verdict"], "unchanged");
        after["selection"][0]["selected"] = json!("amk-guide");
        assert_eq!(compare(&before, &after)?["gains"], json!(["route"]));
        after["probes"][0]["activation_match"] = json!(false);
        assert_eq!(compare(&before, &after)?["verdict"], "regression");
        for (k, v) in [
            ("client", json!("other")),
            ("routing", json!("other")),
            ("suite", json!("v2")),
            ("status", json!("incomplete")),
            ("probes", json!([])),
            (
                "selection",
                json!([after["selection"][0], after["selection"][0]]),
            ),
        ] {
            let mut invalid = after.clone();
            invalid[k] = v;
            assert!(compare(&before, &invalid).is_err());
        }
        Ok(())
    }
    #[tokio::test]
    async fn quota_stops_only_on_client_diagnostics() {
        let msg = "level=ERROR error=AI_APICallError: Free usage limit reached. private-marker";
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", &format!("echo '{msg}' >&2; exec sleep 8")]);
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(3), output(cmd, true))
                .await
                .unwrap()
                .unwrap_err(),
            "quota_exhausted"
        );
        let mut cmd = Command::new("/bin/echo");
        cmd.arg(msg);
        assert_eq!(output(cmd, true).await.unwrap().trim(), msg);
    }
}
