//! Exercise two independent hosted clients with a disposable repository and vault.
#[path = "handoff/correction_eval.rs"]
mod correction_eval;
#[path = "handoff/opencode.rs"]
mod opencode;
use anyhow::{bail, ensure, Context, Result};
use clap::Parser;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, IsTerminal, Read},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, process::Command};
use uuid::Uuid;
use zeroize::Zeroizing;
#[derive(Parser)]
struct Args {
    #[arg(long,conflicts_with_all=["prompt","credential_stdin"])]
    web_profiles: Option<PathBuf>,
    #[arg(long, requires_all = ["web_profiles","codex_model","peer_model"])]
    correction_eval: bool,
    #[arg(long, requires = "correction_eval")]
    codex_model: Option<String>,
    #[arg(long, requires = "correction_eval", group = "peer_model")]
    copilot_model: Option<String>,
    #[arg(long, requires = "web_profiles", group = "peer_model")]
    opencode_model: Option<String>,
    #[arg(long, conflicts_with = "credential_stdin")]
    prompt: bool,
    #[arg(long, hide = true)]
    credential_stdin: bool,
}
type Env = BTreeMap<String, String>;
struct Lab {
    repo: PathBuf,
    env: Env,
}
impl Lab {
    async fn run(
        &self,
        program: &str,
        args: &[&str],
        extra: &Env,
        input: Option<&str>,
    ) -> Result<String> {
        let mut cmd = Command::new(program);
        cmd.current_dir(&self.repo)
            .args(args)
            .env_clear()
            .envs(&self.env)
            .envs(extra)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().context("cannot start lab command")?;
        let output = tokio::time::timeout(Duration::from_secs(180), async {
            if let Some(value) = input {
                child
                    .stdin
                    .take()
                    .context("missing private pipe")?
                    .write_all(value.as_bytes())
                    .await?;
            }
            Ok::<_, anyhow::Error>(child.wait_with_output().await?)
        })
        .await
        .context("lab command timed out")??;
        ensure!(output.status.success(), "lab command failed: {program}");
        Ok(String::from_utf8(output.stdout)?)
    }
    async fn agent(&self, client: &str, prompt: &str, server: &Value, env: &Env) -> Result<String> {
        if client == "opencode" {
            return opencode::call(self, prompt, server, env).await;
        }
        if client == "copilot" {
            let config = json!({"mcpServers":{"lab-handoff":server}}).to_string();
            let prompt = prompt.replace("agent-memory-kit", "lab-handoff");
            let mut opts = vec![
                "-p",
                &prompt,
                "--no-ask-user",
                "--no-auto-update",
                "--disable-builtin-mcps",
                "--disable-mcp-server",
                "agent-memory-kit",
                "--additional-mcp-config",
                &config,
                "--allow-tool=lab-handoff",
            ];
            if let Some(model) = env.get("AMK_EVAL_MODEL") {
                let usage = tempfile::NamedTempFile::new()?;
                let expected = model.strip_prefix("default:").unwrap_or(model);
                if !model.starts_with("default:") {
                    opts.extend(["--model", model]);
                }
                opts.extend([
                    "--silent",
                    "--no-custom-instructions",
                    "--usage-output-file",
                    usage.path().to_str().context("usage path")?,
                ]);
                let response = self.run(client, &opts, env, None).await?;
                let stats: Value = serde_json::from_slice(&fs::read(usage.path())?)?;
                ensure!(
                    stats["currentModel"] == expected
                        && stats["modelMetrics"]
                            .as_object()
                            .is_some_and(
                                |models| models.len() == 1 && models.contains_key(expected)
                            ),
                    "Copilot used a different model than requested"
                );
                return Ok(response);
            }
            return self.run(client, &opts, env, None).await;
        }
        let mut opts = vec![
            "exec".into(),
            "--ephemeral".into(),
            "--sandbox".into(),
            "read-only".into(),
            "--skip-git-repo-check".into(),
        ];
        for (k, v) in [
            (
                "mcp_servers.agent-memory-kit.enabled_tools".into(),
                server["tools"].clone(),
            ),
            (
                "mcp_servers.agent-memory-kit.tools.amk_brief.approval_mode".into(),
                json!("approve"),
            ),
            (
                "mcp_servers.agent-memory-kit.tools.amk_record.approval_mode".into(),
                json!("approve"),
            ),
            (
                "mcp_servers.agent-memory-kit.command".into(),
                server["command"].clone(),
            ),
            (
                "mcp_servers.agent-memory-kit.args".into(),
                server["args"].clone(),
            ),
            (
                "mcp_servers.agent-memory-kit.env.HOME".into(),
                server["env"]["HOME"].clone(),
            ),
            (
                format!("projects.{}.trust_level", json!(self.repo)),
                json!("trusted"),
            ),
        ] {
            opts.extend(["-c".into(), format!("{k}={v}")]);
        }
        if let Some(model) = env.get("AMK_EVAL_MODEL") {
            opts.extend(["--model".into(), model.clone()]);
        }
        opts.push(prompt.into());
        self.run(
            client,
            &opts.iter().map(String::as_str).collect::<Vec<_>>(),
            env,
            None,
        )
        .await
    }
}
async fn exercise(args: Args) -> Result<()> {
    let path = env::var("PATH")?;
    let executable = |name: &str| {
        env::split_paths(&path)
            .map(|p| p.join(name))
            .find(|p| p.is_file())
    };
    let peer = if args.opencode_model.is_some() {
        "opencode"
    } else {
        "copilot"
    };
    let missing: Vec<_> = ["codex", peer, "amk", "basic-memory", "git"]
        .into_iter()
        .filter(|x| executable(x).is_none())
        .collect();
    if !missing.is_empty() {
        if args.credential_stdin || args.web_profiles.is_some() {
            bail!("required lab clients unavailable")
        }
        println!("not_run: missing executables: {}", missing.join(", "));
        return Ok(());
    }
    let mut keys = Zeroizing::new([
        env::var("AMK_LAB_CODEX_API_KEY").unwrap_or_default(),
        env::var("AMK_LAB_COPILOT_TOKEN").unwrap_or_default(),
    ]);
    if args.credential_stdin {
        let mut buf = Zeroizing::new(Vec::new());
        io::stdin().take(200001).read_to_end(&mut buf)?;
        ensure!(buf.len() <= 200000, "invalid private input");
        *keys = serde_json::from_slice(&buf).context("invalid private input")?;
        ensure!(keys.iter().all(|v| !v.is_empty()), "empty private input")
    }
    if args.prompt {
        ensure!(io::stdin().is_terminal(), "interactive terminal required");
        for (i, label) in ["OpenAI lab API key: ", "GitHub Copilot lab token: "]
            .iter()
            .enumerate()
        {
            if keys[i].is_empty() {
                keys[i] = rpassword::prompt_password(label)?
            }
        }
    }
    if args.web_profiles.is_none() && keys.iter().any(String::is_empty) {
        println!("not_run: dedicated lab credentials required");
        return Ok(());
    }
    let tmp = tempfile::Builder::new()
        .prefix("amk-hosted-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let home = tmp.path();
    let repo = home.join("repo");
    let vault = home.join("vault");
    let proxy = home.join("proxy");
    for dir in [&repo, &vault, &proxy] {
        fs::create_dir(dir)?
    }
    let mut lab = Lab {
        repo,
        env: [
            ("HOME", home.to_str().context("invalid home")?),
            ("PATH", &path),
            ("LANG", "C.UTF-8"),
            ("HF_HUB_OFFLINE", "1"),
            ("BASIC_MEMORY_NO_PROMOS", "1"),
        ]
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect(),
    };
    let empty = Env::new();
    lab.run("git", &["init", "-q"], &empty, None).await?;
    lab.run(
        "basic-memory",
        &[
            "project",
            "add",
            "atlas-lab",
            vault.to_str().unwrap(),
            "--local",
        ],
        &empty,
        None,
    )
    .await?;
    lab.run("amk", &["bind", "--project", "atlas-lab"], &empty, None)
        .await?;
    let launcher = executable("amk").unwrap().canonicalize()?;
    fs::write(
        proxy.join("launcher"),
        launcher.as_os_str().as_encoded_bytes(),
    )?;
    fs::copy(
        env::current_exe()?.with_file_name("amk-trace"),
        proxy.join("amk"),
    )?;
    lab.env
        .insert("PATH".into(), format!("{}:{path}", proxy.display()));
    let profiles = home.join("profiles");
    let data: Value = serde_json::from_str(
        &lab.run(
            launcher.to_str().unwrap(),
            &["client-profile", profiles.to_str().unwrap()],
            &empty,
            None,
        )
        .await?,
    )?;
    lab.env.insert("PATH".into(), path);
    let mut desktop = Env::new();
    let using_web = args.web_profiles.is_some();
    let homes = if let Some(dir) = args.web_profiles {
        let dir = dir.canonicalize()?;
        ensure!(
            dir.join("codex").is_dir() && dir.join(peer).is_dir(),
            "missing web profiles"
        );
        for key in ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"] {
            if let Ok(v) = env::var(key) {
                desktop.insert(key.into(), v);
            }
        }
        [dir.join("codex"), dir.join(peer)]
    } else {
        [
            PathBuf::from(data["codex"].as_str().context("missing codex profile")?),
            PathBuf::from(
                data["copilot"]
                    .as_str()
                    .context("missing copilot profile")?,
            ),
        ]
    };
    let mut codex = desktop.clone();
    let mut partner = desktop;
    codex.insert("CODEX_HOME".into(), homes[0].display().to_string());
    if let Some(model) = args.opencode_model {
        let auth = homes[1].join("auth.json");
        ensure!(auth.is_file(), "missing OpenCode lab auth.json");
        partner.insert("AMK_OPENCODE_AUTH".into(), auth.display().to_string());
        partner.insert("AMK_EVAL_MODEL".into(), model);
    } else {
        partner.insert("COPILOT_HOME".into(), homes[1].display().to_string());
    }
    if !using_web {
        lab.run(
            "codex",
            &["login", "--with-api-key"],
            &codex,
            Some(&keys[0]),
        )
        .await?;
        partner.insert("COPILOT_GITHUB_TOKEN".into(), keys[1].clone());
    }
    let server = json!({"command":proxy.join("amk"),"args":["--repo",lab.repo,"mcp"],"type":"stdio","tools":["amk_brief","amk_record"],"env":{"HOME":home}});
    let calls = proxy.join("calls");
    if args.correction_eval {
        codex.insert("AMK_EVAL_MODEL".into(), args.codex_model.unwrap());
        if let Some(model) = args.copilot_model {
            partner.insert("AMK_EVAL_MODEL".into(), model);
        }
        ensure!(partner.contains_key("AMK_EVAL_MODEL"), "missing peer model");
        return correction_eval::run(&lab, &server, &calls, &codex, peer, &partner).await;
    }
    for (writer, reader, we, re) in [
        ("codex", peer, &codex, &partner),
        (peer, "codex", &partner, &codex),
    ] {
        let key = format!("handoff-{writer}");
        let text = format!("Handoff-{}", Uuid::new_v4().simple());
        let fields = json!({"key":key,"text":text,"reason":"Synthetic handoff check","source":format!("fixture:{writer}"),"op":Uuid::new_v4()});
        fs::write(&calls, "")?;
        lab.agent(writer,&format!("Call the agent-memory-kit amk_record tool with exactly these JSON arguments: {fields}"),&server,we).await?;
        let record: Value = serde_json::from_str(
            &lab.run(
                "amk",
                &["review"],
                &empty,
                Some(&json!({"key":key}).to_string()),
            )
            .await?,
        )?;
        ensure!(
            record["status"] == "ok"
                && fs::read_to_string(&calls)?
                    .lines()
                    .any(|l| l == "amk_record"),
            "missing writer evidence"
        );
        fs::write(&calls, "")?;
        let result=lab.agent(reader,&format!("Use the agent-memory-kit amk_brief tool with task {key}. Return only the stored text value for key {key}."),&server,re).await?;
        ensure!(
            result.contains(&text)
                && fs::read_to_string(&calls)?
                    .lines()
                    .any(|l| l == "amk_brief"),
            "missing reader evidence"
        );
        println!("pass: {writer} to {reader}");
    }
    Ok(())
}
fn main() -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(exercise(Args::parse()))
}

#[test]
fn accepts_either_peer_for_correction_eval() {
    let args = [
        "amk-handoff",
        "--web-profiles",
        "lab",
        "--correction-eval",
        "--codex-model",
        "test",
    ];
    assert!(Args::try_parse_from(args).is_err());
    for model in ["--copilot-model", "--opencode-model"] {
        assert!(Args::try_parse_from(args.into_iter().chain([model, "test"])).is_ok());
    }
    assert!(Args::try_parse_from(args.into_iter().chain([
        "--copilot-model",
        "a",
        "--opencode-model",
        "b"
    ]))
    .is_err());
}
