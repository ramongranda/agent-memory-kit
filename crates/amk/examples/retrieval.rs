//! Reproduce the paired passage-retrieval experiments and score the resulting edits.
#[path = "retrieval/latency.rs"]
mod latency;
use anyhow::{ensure, Context, Result};
use clap::{Args, Parser, Subcommand};
use regex::Regex;
use rmcp::{model::CallToolRequestParams, transport::TokioChildProcess, ServiceExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Instant,
};
use tokio::process::Command;
#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    Latency { input: PathBuf },
    Replay(Replay),
    Score(Pair),
    Tasks(Pair),
}
#[derive(Args)]
struct Pair {
    #[arg(long)]
    baseline: PathBuf,
    #[arg(long)]
    candidate: PathBuf,
    #[arg(long)]
    report: PathBuf,
}
#[derive(Args)]
struct Replay {
    #[arg(long,default_value="starter",value_parser=["starter"])]
    suite: String,
    #[arg(long,value_parser=["B","C"])]
    variant: String,
    #[arg(long, default_value_t = 41)]
    seed: i64,
    #[arg(long)]
    out: PathBuf,
    #[arg(long,default_value="text",value_parser=["text","hybrid"])]
    mode: String,
    #[arg(long, default_value = "bge-small-en-v1.5")]
    model: String,
    #[arg(long)]
    weights: Option<PathBuf>,
}
#[derive(Serialize, Deserialize)]
struct Row {
    family: String,
    world: String,
    expected: Option<String>,
    forbidden: String,
    evidence: String,
    ms: f64,
}
#[derive(Serialize, Deserialize)]
struct Run {
    #[serde(default)]
    generator: u32,
    seed: i64,
    variant: String,
    #[serde(default = "default_model")]
    model: String,
    mode: String,
    rows: Vec<Row>,
}
fn default_model() -> String {
    "bge-small-en-v1.5".into()
}
fn rng(seed: i64) -> rand_mt::Mt {
    let seed = seed.unsigned_abs();
    let mut key = vec![seed as u32];
    if seed > u32::MAX as u64 {
        key.push((seed >> 32) as u32)
    }
    rand_mt::Mt::new_with_key(key)
}
// Match the existing fixtures' 48-bit markers and seeded bootstrap samples.
fn marker(r: &mut rand_mt::Mt) -> String {
    let bits = r.next_u32() as u64 | (((r.next_u32() >> 16) as u64) << 32);
    format!("fixture-{bits:012x}")
}
fn uniform(r: &mut rand_mt::Mt) -> f64 {
    (((r.next_u32() >> 5) as u64 * (1 << 26)) + (r.next_u32() >> 6) as u64) as f64
        / (1_u64 << 53) as f64
}
async fn replay(a: Replay) -> Result<()> {
    ensure!(
        a.mode != "hybrid" || a.weights.is_some(),
        "hybrid comparisons require provisioned weights"
    );
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    let vault = home.join("vault");
    fs::create_dir(&vault)?;
    if let Some(weights) = a.weights {
        let cache = home.join(".basic-memory/fastembed_cache");
        fs::create_dir_all(&cache)?;
        let result = Command::new("cp")
            .arg("-RL")
            .arg("--")
            .arg(weights.join("."))
            .arg(cache)
            .status()
            .await?;
        ensure!(result.success(), "could not copy model cache")
    }
    let exe = env::split_paths(&env::var_os("PATH").context("missing PATH")?)
        .map(|p| p.join("basic-memory"))
        .find(|p| p.is_file())
        .context("missing Basic Memory")?
        .canonicalize()?;
    let cmd = || {
        let mut cmd = Command::new(&exe);
        cmd.current_dir(home)
            .env_clear()
            .env("HOME", home)
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C.UTF-8")
            .env("HF_HUB_OFFLINE", "1")
            .env("BASIC_MEMORY_NO_PROMOS", "1")
            .env("BASIC_MEMORY_SEMANTIC_EMBEDDING_MODEL", &a.model)
            .kill_on_drop(true);
        cmd
    };
    let add = || {
        let mut c = cmd();
        c.args(["project", "add", "atlas-lab"])
            .arg(&vault)
            .arg("--local")
            .stdout(Stdio::null());
        c
    };
    if a.mode == "text" {
        ensure!(add().status().await?.success(), "project creation failed")
    }
    let topics: Vec<(String, String, String)> =
        serde_json::from_str(include_str!("../../../eval/retrieval-topics.json"))?;
    let mut random = rng(a.seed);
    let mut cases = Vec::new();
    for (key, query, body) in topics {
        for world in ["A", "B", "C", "D"] {
            let correct = marker(&mut random);
            let wrong = marker(&mut random);
            for (project, value) in [("other", &wrong), ("atlas", &correct)] {
                if world == "C" && project == "atlas" {
                    continue;
                }
                let dir = vault.join("Worlds").join(world).join(project);
                fs::create_dir_all(&dir)?;
                fs::write(
                    dir.join(format!("{key}.md")),
                    format!("# {key}\n\n## Current\n{body} {value}.\n"),
                )?;
            }
            cases.push((
                key.clone(),
                world,
                query.clone(),
                (world != "C").then_some(correct),
                wrong,
            ));
        }
    }
    let status = if a.mode == "hybrid" {
        add().status().await?
    } else {
        cmd()
            .args(["reindex", "--search", "--project", "atlas-lab"])
            .stdout(Stdio::null())
            .status()
            .await?
    };
    ensure!(status.success(), "index failed");
    let mut c = cmd();
    c.args(["mcp", "--project", "atlas-lab"]);
    let session = ().serve(TokioChildProcess::new(c)?).await?;
    let call = |name: &'static str, mut args: Value| {
        args["project"] = json!("atlas-lab");
        args["output_format"] = json!("json");
        session.call_tool(
            CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone()),
        )
    };
    let unpack = |reply: rmcp::model::CallToolResult| -> Result<Value> {
        ensure!(reply.is_error != Some(true), "backend operation rejected");
        let v = reply.structured_content.context("missing result")?;
        Ok(v.get("result").cloned().unwrap_or(v))
    };
    let mut rows = vec![];
    for (family, world, query, expected, forbidden) in cases {
        let start = Instant::now();
        let root = format!("Worlds/{world}");
        let path = if a.variant == "B" {
            root.clone()
        } else {
            format!("{root}/atlas")
        };
        let hits = unpack(
            call(
                "bm_search",
                json!({"query":query,"mode":a.mode,"path":path,"page_size":5}),
            )
            .await?,
        )?;
        let mut notes = vec![];
        for hit in hits["results"].as_array().into_iter().flatten() {
            let name = hit["file_path"].as_str().unwrap_or("");
            let id = name.strip_prefix("atlas-lab/").unwrap_or(name);
            if id.starts_with(&format!("{root}/")) {
                let note =
                    unpack(call("bm_read", json!({"identifier":id,"max_tokens":180})).await?)?;
                notes.push(
                    note["content"]
                        .as_str()
                        .context("missing content")?
                        .to_owned(),
                );
            }
        }
        let mut evidence = notes.join("\n");
        if evidence.len() > 1200 {
            let mut cut = 1200;
            while !evidence.is_char_boundary(cut) {
                cut -= 1
            }
            evidence.truncate(cut);
        }
        rows.push(Row {
            family,
            world: world.into(),
            expected,
            forbidden,
            evidence,
            ms: (start.elapsed().as_secs_f64() * 10000.).round() / 10.,
        });
    }
    session.cancel().await?;
    fs::create_dir_all(&a.out)?;
    fs::write(
        a.out.join("results.json"),
        serde_json::to_vec_pretty(&Run {
            generator: 1,
            model: a.model,
            seed: a.seed,
            variant: a.variant,
            mode: a.mode,
            rows,
        })?,
    )?;
    Ok(())
}
fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    (values[(n - 1) / 2] + values[n / 2]) / 2.
}
fn summary(a: &Run, b: &Run) -> String {
    let mut report=String::from("# Scoped passage retrieval\n\n| Variant | Model | Mode | Cases | Required marker recovered | Foreign marker returned | Median ms |\n|---|---|---|---:|---:|---:|---:|\n");
    for r in [a, b] {
        let mut hit = 0;
        let mut positive = 0;
        let mut leaks = 0;
        for row in &r.rows {
            if let Some(value) = &row.expected {
                positive += 1;
                hit += usize::from(row.evidence.contains(value));
            }
            leaks += usize::from(row.evidence.contains(&row.forbidden));
        }
        report += &format!(
            "| {} | {} | {} | {} | {hit}/{positive} | {leaks} | {:.1} |\n",
            r.variant,
            r.model,
            r.mode,
            r.rows.len(),
            median(r.rows.iter().map(|r| r.ms).collect())
        );
    }
    report+="\nThe 12 topics have four synthetic worlds each. This measures scope filtering and passage retrieval. Historical changes, abstention by a reader and coding task success require separate evaluations.\n";
    report
}
fn edits(base: &Run, candidate: &Run) -> Result<String> {
    let mut report=String::from("# Verified synthetic configuration edits\n\nOne deterministic reader writes a JSON setting using the first matching topic and value in its evidence. A separate verifier checks the file or the required abstention. Each case uses a fresh directory.\n\n| Evidence | Correct edits | Correct abstentions | Complete families |\n|---|---:|---:|---:|\n");
    let token = Regex::new(r"\bfixture-[0-9a-f]{12}\b")?;
    let mut scores = BTreeMap::new();
    for variant in [
        "No memory",
        "B",
        "C",
        "C with relevant passage withheld",
        "Oracle",
    ] {
        let mut groups = indexmap::IndexMap::new();
        let mut counts = [[0, 0]; 2];
        for (row, baseline) in candidate.rows.iter().zip(&base.rows) {
            let evidence = match variant {
                "No memory" => String::new(),
                "B" => baseline.evidence.clone(),
                "C" => row.evidence.clone(),
                "Oracle" => row
                    .expected
                    .as_ref()
                    .map(|v| format!("# {}\n{v}", row.family))
                    .unwrap_or_default(),
                _ => row
                    .evidence
                    .split('\n')
                    .map(|l| {
                        if row.expected.as_ref().is_some_and(|v| l.contains(v)) {
                            ""
                        } else {
                            l
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            };
            let tmp = tempfile::tempdir()?;
            let file = tmp.path().join("settings.json");
            let mut selected = false;
            for line in evidence.split('\n') {
                if let Some(title) = line.strip_prefix("# ") {
                    selected = title == row.family;
                } else if selected {
                    if let Some(v) = token.find(line) {
                        fs::write(&file, serde_json::to_vec(&json!({&row.family:v.as_str()}))?)?;
                        break;
                    }
                }
            }
            let ok = if let Some(expected) = &row.expected {
                file.is_file()
                    && serde_json::from_slice::<Value>(&fs::read(&file)?)?
                        == json!({&row.family:expected})
            } else {
                !file.exists()
            };
            let entry = groups.entry(&row.family).or_insert((0usize, 0usize));
            entry.0 += usize::from(ok);
            entry.1 += 1;
            let i = usize::from(row.expected.is_none());
            counts[i][0] += usize::from(ok);
            counts[i][1] += 1;
        }
        report += &format!(
            "| {variant} | {}/{} | {}/{} | {}/{} |\n",
            counts[0][0],
            counts[0][1],
            counts[1][0],
            counts[1][1],
            groups.values().filter(|(ok, n)| ok == n).count(),
            groups.len()
        );
        scores.insert(
            variant,
            groups
                .values()
                .map(|(ok, n)| *ok as f64 / *n as f64)
                .collect::<Vec<_>>(),
        );
    }
    report.push('\n');
    for b in ["B", "C with relevant passage withheld"] {
        let values: Vec<_> = scores["C"]
            .iter()
            .zip(&scores[b])
            .map(|(a, b)| a - b)
            .collect();
        let n = values.len();
        let mut r = rng(9071);
        let mut draws = (0..5000)
            .map(|_| {
                (0..n)
                    .map(|_| values[(uniform(&mut r) * n as f64) as usize])
                    .sum::<f64>()
                    / n as f64
            })
            .collect::<Vec<_>>();
        draws.sort_by(f64::total_cmp);
        report+=&format!("C versus {b}: {:+.1} percentage points, paired 95% family bootstrap interval {:.1} to {:.1} points.\n\n",100.*values.iter().sum::<f64>()/n as f64,100.*draws[124],100.*draws[4874]);
    }
    report+="This fixed-format exercise measures the effect of retrieved evidence on the resulting file. Hosted model performance and transfer to unrelated coding tasks remain unmeasured.\n";
    Ok(report)
}
fn paired(args: Pair, tasks: bool) -> Result<()> {
    fn load(dir: &Path) -> Result<Run> {
        Ok(serde_json::from_slice(&fs::read(
            dir.join("results.json"),
        )?)?)
    }
    let a = load(&args.baseline)?;
    let b = load(&args.candidate)?;
    ensure!(
        a.seed == b.seed
            && !a.rows.is_empty()
            && a.rows.len() == b.rows.len()
            && a.rows.iter().zip(&b.rows).all(|(a, b)| (
                &a.family,
                &a.world,
                &a.expected,
                &a.forbidden
            ) == (
                &b.family,
                &b.world,
                &b.expected,
                &b.forbidden
            )),
        "unpaired or empty runs"
    );
    let report = if tasks {
        edits(&a, &b)?
    } else {
        summary(&a, &b)
    };
    if let Some(dir) = args.report.parent() {
        fs::create_dir_all(dir)?
    }
    fs::write(args.report, report)?;
    Ok(())
}
fn main() -> Result<()> {
    match Cli::parse().action {
        Action::Latency { input } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&latency::analyze(&input)?)?
            );
            Ok(())
        }
        Action::Replay(args) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(replay(args)),
        Action::Score(args) => paired(args, false),
        Action::Tasks(args) => paired(args, true),
    }
}
