//! Shared stdio backend and packet instrumentation for disposable benchmark vaults.
use super::*;
use rmcp::{
    model::CallToolRequestParams,
    service::{RoleClient, RunningService},
    transport::TokioChildProcess,
    ServiceExt,
};
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, BufReader};
pub struct Backend {
    session: RunningService<RoleClient, ()>,
    project: String,
}
impl Backend {
    pub async fn start(lab: &Fixture, project: &str, mut command: Command) -> Result<Self> {
        let listing: Value = serde_json::from_str(
            &lab.run(
                "basic-memory",
                &["project", "list", "--local", "--json"],
                None,
                None,
            )
            .await?,
        )?;
        let row = listing["projects"]
            .as_array()
            .context("missing projects")?
            .iter()
            .find(|r| r["name"] == project)
            .context("missing project")?;
        let local = Path::new(row["local_path"].as_str().context("missing local path")?);
        let local = match local.strip_prefix("~") {
            Ok(rest) => lab.home.path().join(rest),
            Err(_) => local.to_owned(),
        };
        ensure!(local.canonicalize()? == lab.vault.canonicalize()? && row["sync"] != true);
        command
            .args(["mcp", "--project", project])
            .env("BASIC_MEMORY_CLOUD_MODE", "false")
            .env("BASIC_MEMORY_SEMANTIC_EMBEDDING_PROVIDER", "fastembed");
        let session = ().serve(TokioChildProcess::new(command)?).await?;
        let tools = session.list_all_tools().await?;
        for name in [
            "bm_search",
            "bm_read",
            "bm_write",
            "bm_context",
            "bm_delete",
            "bm_edit",
        ] {
            ensure!(tools.iter().any(|t| t.name == name));
        }
        Ok(Self {
            session,
            project: project.into(),
        })
    }
    pub async fn call(&self, name: &str, mut args: Value) -> Result<Value> {
        args["project"] = json!(self.project);
        args["output_format"] = json!("json");
        let r = self
            .session
            .call_tool(
                CallToolRequestParams::new(name.to_owned())
                    .with_arguments(args.as_object().unwrap().clone()),
            )
            .await?;
        ensure!(r.is_error != Some(true), "rejected {name}");
        let data = r.structured_content.context("missing result")?;
        let data = data.get("result").unwrap_or(&data);
        ensure!(
            data.is_object()
                && !data
                    .get("error")
                    .is_some_and(|v| !v.is_null() && v != false)
        );
        Ok(data.clone())
    }
    pub async fn close(self) -> Result<()> {
        self.session.cancel().await?;
        Ok(())
    }
    pub async fn packet(
        &self,
        lab: &Fixture,
        profile: &Value,
        args: Value,
    ) -> Result<(Value, [f64; 2])> {
        let mut cmd = lab.command(native()?.to_str().unwrap())?;
        cmd.arg("eval-brief");
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut input = child.stdin.take().context("no stdin")?;
        let mut lines = BufReader::new(child.stdout.take().context("no stdout")?).lines();
        input
            .write_all(format!("{}\n", json!({"profile":profile,"args":args})).as_bytes())
            .await?;
        let mut phases = [0.; 2];
        while let Some(line) = lines.next_line().await? {
            let msg: Value = serde_json::from_str(&line)?;
            if let Some(result) = msg.get("result") {
                drop(input);
                ensure!(child.wait().await?.success());
                return Ok((result.clone(), phases));
            }
            let tool = msg["tool"].as_str().context("missing tool")?;
            let start = Instant::now();
            let reply = match self.call(tool, msg["args"].clone()).await {
                Ok(v) => json!({"result":v}),
                Err(_) => json!({"error":true}),
            };
            if let Some(i) = ["bm_search", "bm_read"].iter().position(|t| *t == tool) {
                phases[i] += start.elapsed().as_secs_f64() * 1000.;
            }
            input.write_all(format!("{reply}\n").as_bytes()).await?;
        }
        bail!("missing retrieval result")
    }
}
pub fn native() -> Result<PathBuf> {
    Ok(env::current_exe()?
        .parent()
        .context("missing examples dir")?
        .parent()
        .context("missing debug dir")?
        .join("amk"))
}
pub async fn profile(lab: &Fixture, args: &[&str]) -> Result<Value> {
    let binding = lab.amk(args, Value::Null).await?;
    let mut profile: Value = serde_json::from_slice(&fs::read(
        binding["profile"].as_str().context("missing profile")?,
    )?)?;
    profile["worktree"] = json!(lab.repo);
    Ok(profile)
}
pub fn report(path: &Path, value: Value) -> Result<()> {
    fs::write(path, format!("{}\n", serde_json::to_string_pretty(&value)?))?;
    Ok(())
}
pub async fn signals(lab: &Fixture, out: &Path) -> Result<()> {
    let scope = "0fe3b591-0aae-48d0-8733-9ebec5add7b1";
    let root = format!("Projects/{scope}");
    let folder = lab.vault.join(&root);
    fs::create_dir_all(&folder)?;
    for n in 0..12 {
        for (name, body) in [
            (format!("seed{n}"), format!("symptom{n} [[bridge{n}]]")),
            (format!("bridge{n}"), format!("Investigate [[leaf{n}]]")),
            (format!("leaf{n}"), format!("Use fixture remedy{n}.")),
        ] {
            fs::write(
                folder.join(format!("{name}.md")),
                format!("# {name}\n\n{body}\n"),
            )?;
        }
    }
    lab.run(
        "basic-memory",
        &["reindex", "--search", "--project", "atlas-lab"],
        None,
        None,
    )
    .await?;
    let mut profile = profile(lab, &["bind", "--project", "atlas-lab", "--scope", scope]).await?;
    let backend = Backend::start(lab, "atlas-lab", lab.command("basic-memory")?).await?;
    let mut data = json!({});
    for hops in 0..=2 {
        profile["graph"] = json!(hops > 0);
        profile["graph_hops"] = json!(hops);
        let mut hits = 0;
        let mut misses = json!({});
        for n in 0..12 {
            let (packet, _) = backend
                .packet(
                    lab,
                    &profile,
                    json!({"task":format!("symptom{n} and symptom{n}")}),
                )
                .await?;
            let items = packet["items"].as_array().unwrap();
            if items.iter().any(|r| {
                r["path"] == format!("{root}/leaf{n}.md")
                    && r["text"].as_str().unwrap().contains(&format!("remedy{n}."))
            }) {
                hits += 1;
            } else if hops == 2 {
                misses[n.to_string()] = json!(items
                    .iter()
                    .map(|r| Path::new(r["path"].as_str().unwrap())
                        .file_name()
                        .unwrap()
                        .to_str()
                        .unwrap())
                    .collect::<Vec<_>>());
            }
        }
        data[format!("graph_{hops}_of_12")] = json!(hits);
        if hops == 2 {
            data["two_hop_misses"] = misses;
        }
    }
    profile["graph"] = json!(false);
    let anchor = lab.repo.join("compiler.py");
    fs::write(&anchor, "# fixture\n")?;
    lab.cli("record",json!({"key":"compiler-cache","text":"Rebuild cached exports","reason":"Compiler upgrade","source":"fixture:anchor","op":uuid::Uuid::new_v4(),"files":["compiler.py"]})).await?;
    let query = || json!({"task":"undocumented-failure"});
    for (enabled, key) in [(false, "anchor_False"), (true, "anchor_True")] {
        profile["worktree_anchors"] = json!(enabled);
        let (packet, _) = backend.packet(lab, &profile, query()).await?;
        data[key] = json!(packet["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["key"] == "compiler-cache"));
    }
    fs::write(anchor, "# changed fixture\n")?;
    data["changed_anchor_status"] =
        backend.packet(lab, &profile, query()).await?.0["status"].clone();
    backend.close().await?;
    report(out, data)
}

const TASKS: [(&str, &str, &str, &str); 10] = [
    (
        "renderer",
        "Locate the Markdown section parser",
        "crates/amk/src/passages.rs",
        "fn sections(",
    ),
    (
        "recipes",
        "Locate recipe evidence review",
        "crates/amk/src/maintenance.rs",
        "async fn recipe(",
    ),
    (
        "publication",
        "Locate cross repository publication approval",
        "crates/amk/src/publication.rs",
        "async fn publish(",
    ),
    (
        "profiles",
        "Locate MCP client profile generation",
        "crates/amk/src/client_profile.rs",
        "pub fn generate(",
    ),
    (
        "installer",
        "Locate the runtime launcher installer",
        "scripts/install-runtime.sh",
        "amk-resolve",
    ),
    (
        "handoff",
        "Locate hosted client handoff verification",
        "crates/amk/src/bin/amk-handoff.rs",
        "AMK_LAB_CODEX_API_KEY",
    ),
    (
        "restore",
        "Locate portable vault restoration checks",
        "crates/amk/examples/lab.rs",
        "reindex",
    ),
    (
        "anchors",
        "Locate changed file signal evaluation",
        "crates/amk/examples/lab/bench.rs",
        "worktree_anchors",
    ),
    (
        "timeline",
        "Locate temporal regression fixtures runner",
        "crates/amk/tests/temporal.rs",
        "resolve",
    ),
    (
        "continuous",
        "Locate the runtime CI workflow",
        ".github/workflows/memory-runtime.yml",
        "--example lab -- runtime",
    ),
];
pub async fn repo_pilot(lab: &mut Fixture, out: &Path) -> Result<()> {
    let workspaces = PathBuf::from(env::var_os("HOME").context("missing home")?).join("workspaces");
    fs::create_dir_all(&workspaces)?;
    let scratch = tempfile::Builder::new()
        .prefix("amk-pilot-")
        .tempdir_in(workspaces)?;
    let checkout = scratch.path().join("checkout");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    lab.run(
        "git",
        &[
            "clone",
            "--quiet",
            "--no-hardlinks",
            source.to_str().unwrap(),
            checkout.to_str().unwrap(),
        ],
        None,
        None,
    )
    .await?;
    lab.repo = checkout;
    let profile = profile(lab, &["bind", "--project", "pilot"]).await?;
    for (i, (key, question, target, marker)) in TASKS.iter().enumerate() {
        ensure!(
            fs::read_to_string(lab.repo.join(target))?.contains(marker),
            "missing fixture marker: {target}"
        );
        let mut row = json!({"key":key,"reason":question,"source":format!("repository:{target}"),"op":uuid::Uuid::new_v4()});
        if i % 2 == 1 {
            row["text"] = json!(format!("Edit `{}`.", TASKS[i - 1].2));
            row["base"] = lab.cli("record", row.clone()).await?["checksum"].clone();
            row["op"] = json!(uuid::Uuid::new_v4());
        }
        row["text"] = json!(format!("Edit `{target}`."));
        let saved = lab.cli("record", row).await?;
        ensure!(saved["status"] == "created" || saved["status"] == "updated");
    }
    let matcher = regex::Regex::new(r"Edit `([\w./-]+)`\.")?;
    let mut cases = Vec::new();
    for round in 0..2 {
        let backend = Backend::start(lab, "pilot", lab.command("basic-memory")?).await?;
        for (n, (key, question, target, marker)) in TASKS.iter().enumerate() {
            let mut variants = ["direct", "amk"];
            if (n + round) % 2 == 1 {
                variants.reverse();
            }
            for variant in variants {
                let mut packets = Vec::new();
                if variant == "amk" {
                    let result = backend
                        .packet(lab, &profile, json!({"task":question}))
                        .await?
                        .0;
                    packets.extend(
                        result["items"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|r| r["text"].as_str().unwrap().to_string()),
                    );
                } else {
                    let result = backend
                        .call(
                            "bm_search",
                            json!({"query":question,"mode":"text","page_size":5}),
                        )
                        .await?;
                    for hit in result["results"].as_array().into_iter().flatten() {
                        let id = hit["file_path"]
                            .as_str()
                            .unwrap()
                            .trim_start_matches("pilot/");
                        packets.push(
                            backend
                                .call("bm_read", json!({"identifier":id,"max_tokens":350}))
                                .await?["content"]
                                .as_str()
                                .unwrap()
                                .to_string(),
                        );
                    }
                }
                let mut budget = 1200;
                let mut selected = None;
                for packet in packets {
                    let bytes = &packet.as_bytes()[..packet.len().min(budget)];
                    let text = String::from_utf8_lossy(bytes);
                    if let Some(m) = matcher.captures_iter(&text).last() {
                        selected = Some(m[1].to_owned());
                        break;
                    }
                    budget -= bytes.len();
                }
                cases.push(json!({"round":round+1,"task":key,"profile":variant,"selected":selected,"verified":selected.as_deref()==Some(*target) && fs::read_to_string(lab.repo.join(target))?.contains(marker),"obsolete":n%2==1 && selected.as_deref()==Some(TASKS[n-1].2)}));
            }
        }
        backend.close().await?;
    }
    let rev = lab.run("git", &["rev-parse", "HEAD"], None, None).await?;
    report(
        out,
        json!({"checkout":rev.trim(),"reader":"last visible path in highest ranked matching packet","cases":cases}),
    )
}
