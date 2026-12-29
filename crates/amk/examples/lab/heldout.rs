//! Evaluate bitemporal retrieval on fixed-seed unseen scopes, sharing one backend per run.
use super::{bench::*, *};
use clap::Args;
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, BufReader};
const BASELINE: &str = "8047065aa45608da532a465473dc009d322024f4";
const TREATMENTS: [&str; 5] = [
    "A_no_memory",
    "B_project",
    "C_scope",
    "D_resolver",
    "E_oracle",
];
#[derive(Args)]
pub struct Options {
    #[arg(long, default_value_t = 50)]
    families: usize,
    #[arg(long, default_value_t = 1000)]
    notes: usize,
    #[arg(long)]
    compare: bool,
    #[arg(long)]
    profile: bool,
    #[arg(long)]
    backend_trace: bool,
    #[arg(long,conflicts_with_all=["compare","profile","backend_trace"])]
    paired_latency: bool,
    /// Allow the current empty packet to include its documented diagnostic.
    #[arg(long, requires = "paired_latency")]
    allow_empty_reason: bool,
    #[arg(long, default_value_t = 9071)]
    seed: i64,
    #[arg(long)]
    out: PathBuf,
}
fn stamp(day: u32) -> String {
    format!("2026-03-{day:02}T12:00:00Z")
}
fn id(r: &mut rand_mt::Mt) -> String {
    let mut bits = 0_u128;
    for i in 0..4 {
        bits |= (r.next_u32() as u128) << (32 * i);
    }
    uuid::Builder::from_random_bytes(bits.to_be_bytes())
        .into_uuid()
        .to_string()
}
struct World {
    scope: String,
    cuts: Vec<(u32, u32, Option<String>)>,
}
fn seed(lab: &Fixture, o: &Options) -> Result<Vec<Vec<World>>> {
    ensure!(
        o.families > 0 && o.families <= o.notes / 3,
        "at least three notes per family required"
    );
    let number = o.seed.unsigned_abs();
    let mut key = vec![number as u32];
    if number > u32::MAX as u64 {
        key.push((number >> 32) as u32);
    }
    let mut rng = rand_mt::Mt::new_with_key(key);
    let mut groups = Vec::new();
    for family in 0..o.families {
        let mut worlds = Vec::new();
        for count in [1, 1, 0, 2] {
            let scope = id(&mut rng);
            let folder = lab.vault.join("Projects").join(&scope);
            fs::create_dir_all(&folder)?;
            let mut ids = Vec::new();
            let mut texts = Vec::new();
            let mut sections = Vec::new();
            for i in 0..count {
                let revision = id(&mut rng);
                let bits = rng.next_u32() as u64 | (rng.next_u32() as u64) << 32;
                let text = format!("X-Atlas-{bits:016x}");
                // Keep the historical row field order for comparable note sizes and checksums.
                let fields = [
                    ("id", json!(revision)),
                    ("key", json!("export-header")),
                    ("scope", json!(scope)),
                    ("recorded_at", json!(stamp(if i == 0 { 1 } else { 8 }))),
                    ("valid_from", json!(stamp(if i == 0 { 1 } else { 5 }))),
                    ("valid_to", Value::Null),
                    ("text", json!(text)),
                    ("reason", json!("legacy exporter")),
                    ("source", json!(format!("ticket-{family}-{i}"))),
                    ("supersedes", json!(ids)),
                    ("kind", json!("decision")),
                    ("files", json!([])),
                ];
                let encoded = fields
                    .iter()
                    .map(|(k, v)| format!("{}:{v}", json!(k)))
                    .collect::<Vec<_>>()
                    .join(",");
                sections.push(format!(
                    "\n## {revision}\n{text}\n\n<!-- amk:revision -->\n```json\n{{{encoded}}}\n```"
                ));
                ids.push(revision);
                texts.push(text);
            }
            if count != 0 {
                fs::write(
                    folder.join("export-header.md"),
                    format!("# export-header\n{}\n", sections.join("\n")),
                )?;
            }
            let mut cuts = vec![(9, 9, texts.last().cloned())];
            if count == 2 {
                cuts.extend([
                    (6, 7, texts.first().cloned()),
                    (4, 9, texts.first().cloned()),
                ]);
            }
            worlds.push(World { scope, cuts });
        }
        groups.push(worlds);
    }
    for i in 0..(o.notes - 3 * o.families) {
        let dir = lab
            .vault
            .join("Projects")
            .join(&groups[i % o.families][i % 4].scope);
        fs::write(
            dir.join(format!("runbook-{i}.md")),
            format!("# Runbook {i}\n\nPipeline worker queue {i}.\n"),
        )?;
    }
    Ok(groups)
}
async fn baseline(backend: &Backend, path: &str) -> Result<String> {
    let hits = backend
        .call(
            "bm_search",
            json!({"query":"export-header","mode":"text","path":path,"page_size":5}),
        )
        .await?;
    let mut packet = String::new();
    for hit in hits["results"].as_array().into_iter().flatten() {
        let name = hit["file_path"]
            .as_str()
            .unwrap_or("")
            .trim_start_matches("atlas-lab/");
        if name.starts_with(&format!("{path}/")) {
            let row = backend
                .call("bm_read", json!({"identifier":name,"max_tokens":300}))
                .await?;
            packet.push_str(row["content"].as_str().context("missing note")?);
            packet.push('\n');
            if packet.len() >= 1200 {
                break;
            }
        }
    }
    Ok(String::from_utf8_lossy(&packet.as_bytes()[..packet.len().min(1200)]).into_owned())
}
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn python() -> Result<PathBuf> {
    let backend = env::split_paths(&env::var_os("PATH").context("missing PATH")?)
        .map(|p| p.join("basic-memory"))
        .find(|p| p.is_file())
        .context("missing basic-memory")?
        .canonicalize()?;
    Ok(backend.with_file_name("python"))
}
/// Build against the stable ABI and import into the provider's own interpreter.
/// Cargo uses the developer toolchain; the interpreter runs in the isolated lab HOME.
async fn adapter(lab: &Fixture, baseline: Option<&Path>) -> Result<Command> {
    let output = Command::new("cargo")
        .current_dir(root())
        .args([
            "build",
            "--locked",
            "-p",
            "amk-eval-bridge",
            "--message-format=json-render-diagnostics",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .output()
        .await?;
    ensure!(
        output.status.success(),
        "could not build the native evaluation adapter: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let library = String::from_utf8(output.stdout)?
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|row| {
            row["reason"] == "compiler-artifact" && row["target"]["name"] == "amk_eval_bridge"
        })
        .and_then(|row| {
            row["filenames"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .find(|p| {
                    p.extension()
                        .is_some_and(|ext| ext == std::env::consts::DLL_EXTENSION)
                })
        })
        .context("Cargo did not report the evaluation adapter library")?;
    let dir = lab.home.path().join("adapter");
    fs::create_dir(&dir)?;
    std::os::unix::fs::symlink(library, dir.join("amk_eval_bridge.so"))?;
    let mut paths = vec![dir];
    let entry = if let Some(source) = baseline {
        paths.push(source.to_owned());
        "import amk_eval_bridge; amk_eval_bridge.historical()"
    } else {
        "import amk_eval_bridge; amk_eval_bridge.trace()"
    };
    let mut cmd = lab.command(python()?.to_str().context("invalid interpreter path")?)?;
    cmd.env("PYTHONPATH", env::join_paths(paths)?)
        .env("PYTHONNOUSERSITE", "1")
        .args(["-P", "-B", "-c", entry]);
    Ok(cmd)
}
async fn trace(lab: &Fixture, hit: &str, miss: &str) -> Result<Value> {
    let log = lab.home.path().join("spans");
    fs::write(&log, "")?;
    let mut cmd = adapter(lab, None).await?;
    cmd.env("AMK_SEARCH_TRACE", &log);
    let session = Backend::start(lab, "atlas-lab", cmd).await?;
    let mut rows = Vec::new();
    for scope in [hit, miss, miss, hit, hit, miss] {
        let offset = fs::metadata(&log)?.len() as usize;
        let start = Instant::now();
        let reply=session.call("bm_search",json!({"query":"export-header","mode":"text","path":format!("Projects/{scope}"),"page_size":20})).await?;
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        let spans = fs::read_to_string(&log)?[offset..]
            .lines()
            .map(serde_json::from_str::<Value>)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        ensure!(
            reply["results"].as_array().is_some_and(|r| !r.is_empty()) == (scope == hit)
                && spans.iter().any(|s| s["phase"] == "scoped_ranked_search")
        );
        rows.push(json!({"answerable":scope==hit,"total_ms":round(elapsed,100.),"spans":spans}));
    }
    session.close().await?;
    Ok(json!(rows))
}
fn round(x: f64, f: f64) -> f64 {
    (x * f).round_ties_even() / f
}
struct Historical {
    child: tokio::process::Child,
    input: tokio::process::ChildStdin,
    output: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
}
impl Historical {
    async fn start(lab: &Fixture) -> Result<Self> {
        let dir = lab.home.path().join("baseline");
        fs::create_dir(&dir)?;
        for name in ["runtime", "sections", "promotion"] {
            let source = lab
                .run(
                    "git",
                    &[
                        "-C",
                        root().to_str().unwrap(),
                        "show",
                        &format!("{BASELINE}:amk_runtime/{name}.py"),
                    ],
                    None,
                    None,
                )
                .await
                .context("historical comparison requires full git history")?;
            fs::write(dir.join(format!("{name}.py")), source)?;
        }
        let mut child = adapter(lab, Some(&dir))
            .await?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
        ensure!(
            output.next_line().await?.as_deref() == Some("ready"),
            "historical runtime failed to initialize"
        );
        Ok(Self {
            child,
            input,
            output,
        })
    }
    async fn packet(
        &mut self,
        backend: &Backend,
        profile: &Value,
        args: Value,
    ) -> Result<(Value, [f64; 2])> {
        self.input
            .write_all(format!("{}\n", json!({"profile":profile,"args":args})).as_bytes())
            .await?;
        let mut times = [0.; 2];
        while let Some(line) = self.output.next_line().await? {
            let msg: Value = serde_json::from_str(&line)?;
            if let Some(result) = msg.get("result") {
                return Ok((result.clone(), times));
            }
            let name = msg["tool"].as_str().context("missing historical call")?;
            let start = Instant::now();
            let reply = match backend.call(name, msg["args"].clone()).await {
                Ok(v) => json!({"result":v}),
                Err(_) => json!({"error":true}),
            };
            if let Some(i) = ["bm_search", "bm_read"].iter().position(|t| *t == name) {
                times[i] += start.elapsed().as_secs_f64() * 1000.;
            }
            self.input
                .write_all(format!("{reply}\n").as_bytes())
                .await?;
        }
        bail!("historical runtime closed")
    }
    async fn close(mut self) -> Result<()> {
        drop(self.input);
        ensure!(self.child.wait().await?.success());
        Ok(())
    }
}
pub async fn replay(lab: &Fixture, o: Options) -> Result<()> {
    let groups = seed(lab, &o)?;
    let start = Instant::now();
    lab.run(
        "basic-memory",
        &["reindex", "--search", "--project", "atlas-lab"],
        None,
        None,
    )
    .await?;
    let ingest = start.elapsed().as_secs_f64();
    let mut profile = json!({"backend":"basic-memory","resolver":native()?,"vault":lab.vault,"root":lab.home.path(),"worktree":lab.home.path(),"project":"atlas-lab","state":lab.home.path().join("state"),"mode":"text","scope":groups[0][0].scope});
    let start = Instant::now();
    let backend = Backend::start(lab, "atlas-lab", lab.command("basic-memory")?).await?;
    let cold = start.elapsed().as_secs_f64();
    let mut historical = if o.paired_latency {
        Some(Historical::start(lab).await?)
    } else {
        None
    };
    let mut paired = Vec::new();
    let mut groupscores = Vec::new();
    let mut totals = [0; 5];
    let mut correct = 0;
    let mut complete = 0;
    let mut max_bytes = 0;
    let mut timings = Vec::new();
    let mut profiles = Vec::new();
    let marker = regex::Regex::new(r"X-Atlas-[0-9a-f]{16}")?;
    for (family, worlds) in groups.iter().enumerate() {
        let mut all = true;
        let mut scores = [0; 5];
        for (world_index, world) in worlds.iter().enumerate() {
            profile["scope"] = json!(world.scope);
            let broad = if o.compare {
                baseline(&backend, "Projects").await?
            } else {
                String::new()
            };
            let scoped = if o.compare {
                baseline(&backend, &format!("Projects/{}", world.scope)).await?
            } else {
                String::new()
            };
            for (cut, (valid, known, expected)) in world.cuts.iter().enumerate() {
                let query = json!({"task":"export-header","valid_at":stamp(*valid),"known_at":stamp(*known)});
                let mut variants = vec!["current"];
                if historical.is_some() {
                    variants.insert(0, "baseline");
                    if (family + world_index + cut) % 2 == 1 {
                        variants.reverse();
                    }
                }
                let mut row = json!({"family":family,"world":world_index,"cut":cut,"answerable":expected.is_some(),"first":variants[0]});
                let mut prior = None;
                for variant in variants {
                    let start = Instant::now();
                    let (result, phases) = if variant == "baseline" {
                        historical
                            .as_mut()
                            .unwrap()
                            .packet(&backend, &profile, query.clone())
                            .await?
                    } else {
                        backend.packet(lab, &profile, query.clone()).await?
                    };
                    let ms = start.elapsed().as_secs_f64() * 1000.;
                    let texts: Vec<_> = result["items"]
                        .as_array()
                        .context("missing items")?
                        .iter()
                        .map(|i| i["text"].as_str().unwrap_or(""))
                        .collect();
                    let ok = texts == expected.as_deref().into_iter().collect::<Vec<_>>()
                        && result["status"] == if expected.is_some() { "ok" } else { "empty" };
                    let mut comparable = result.clone();
                    if historical.is_some() {
                        if o.allow_empty_reason && variant == "current" && expected.is_none() {
                            if let Some(reason) =
                                comparable.as_object_mut().unwrap().remove("empty_reason")
                            {
                                ensure!(
                                    reason == "no_match" || reason == "scope_empty",
                                    "unexpected historical miss reason"
                                );
                                row["current_empty_reason"] = reason;
                            }
                        }
                        ensure!(
                            ok && prior.as_ref().is_none_or(|p| p == &comparable),
                            "packet mismatch in family {family}, world {world_index}, cut {cut}: {variant} returned {result}, prior {prior:?}"
                        );
                        row[variant] = json!({"search":round(phases[0],1000.),"read":round(phases[1],1000.),"total":round(ms,1000.)});
                    }
                    if variant == "current" {
                        correct += usize::from(ok);
                        all &= ok;
                        timings.push(ms);
                        max_bytes = max_bytes.max(result.to_string().len());
                        if o.profile {
                            profiles.push(json!({"search":phases[0],"read":phases[1],"other":ms-phases.iter().sum::<f64>(),"total":ms,"answerable":expected.is_some()}));
                        }
                        if o.compare {
                            let actual = texts.join(" ");
                            for (i, p) in [
                                "",
                                &broad,
                                &scoped,
                                &actual,
                                expected.as_deref().unwrap_or(""),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                scores[i] += usize::from(
                                    marker.find(p).map(|m| m.as_str()) == expected.as_deref(),
                                );
                            }
                        }
                    }
                    prior = Some(comparable);
                }
                if historical.is_some() {
                    paired.push(row);
                }
            }
        }
        complete += usize::from(all);
        groupscores.push(
            TREATMENTS
                .into_iter()
                .zip(scores)
                .collect::<std::collections::BTreeMap<_, _>>(),
        );
        for (sum, score) in totals.iter_mut().zip(scores) {
            *sum += score;
        }
    }
    backend.close().await?;
    if let Some(process) = historical {
        process.close().await?;
        let candidate = lab
            .run(
                "git",
                &["-C", root().to_str().unwrap(), "rev-parse", "HEAD"],
                None,
                None,
            )
            .await?;
        return report(
            &o.out,
            json!({"seed":o.seed,"notes":o.notes,"baseline":BASELINE,"candidate":candidate.trim(),"correct":correct,"cases":timings.len(),"paired_latency_ms":paired}),
        );
    }
    timings.sort_by(f64::total_cmp);
    let n = timings.len();
    let percentile = |p: f64| {
        let pos = (n + 1) as f64 * p - 1.;
        let i = (pos.floor() as usize).min(n - 2);
        timings[i] + (pos - i as f64) * (timings[i + 1] - timings[i])
    };
    let mut usage = std::mem::MaybeUninit::uninit();
    // getrusage initializes the struct on success. Linux reports ru_maxrss in KiB.
    ensure!(unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, usage.as_mut_ptr()) } == 0);
    let peak = unsafe { usage.assume_init() }.ru_maxrss;
    let mut index_bytes = 0;
    for entry in fs::read_dir(lab.home.path().join(".basic-memory"))? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().contains(".db") && entry.file_type()?.is_file() {
            index_bytes += entry.metadata()?.len();
        }
    }
    let mut data = json!({"seed":o.seed,"notes":o.notes,"scope_families":o.families,"complete_families":complete,"cases":n,"correct":correct,"mode":"text","cold_seconds":round(cold,100.),"index_seconds":round(ingest,100.),"p50_ms":round(percentile(0.5),10.),"p95_ms":round(percentile(0.95),10.),"max_response_bytes":max_bytes,"peak_child_kib":peak,"index_bytes":index_bytes,"reader":"deterministic exact-match verifier"});
    if o.profile {
        data["query_profile_ms"] = json!(profiles);
    }
    if o.backend_trace {
        data["backend_trace"] = trace(lab, &groups[0][0].scope, &groups[0][2].scope).await?;
    }
    if o.compare {
        data["first_value_reader"] = json!(TREATMENTS
            .into_iter()
            .zip(totals)
            .collect::<std::collections::BTreeMap<_, _>>());
        data["paired_per_scope_group"] = json!(groupscores);
    }
    report(&o.out, data)?;
    ensure!(correct == n, "scope or timeline regression");
    Ok(())
}
