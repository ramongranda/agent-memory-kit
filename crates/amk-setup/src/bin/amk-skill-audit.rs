//! Audit reviewed skill evidence without credentials or hosted model calls.
use amk_setup::suite::{cases, digest, hashes, probes, Cases};
use amk_setup::{catalog, Pack};
use anyhow::{ensure, Context, Result};
use chrono::{NaiveDate, Utc};
use clap::Parser;
use regex::Regex;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
type Finding = (String, String, String);
const CLIENTS: [&str; 3] = ["codex", "copilot", "opencode"];
fn read(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn mapping(cases: &Cases) -> BTreeMap<String, String> {
    cases
        .iter()
        .map(|(k, _, v)| (k.clone(), v.clone()))
        .chain(probes().into_iter().map(|(k, _, v, _)| (k, v)))
        .collect()
}
fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().with_context(|| format!("missing {k}"))
}
fn capture(trial: &Value, pack: &Pack, cases: &Cases, day: NaiveDate) -> Result<Value> {
    let client = text(trial, "client")?;
    let expected = mapping(cases);
    let mut scores = BTreeMap::new();
    let mut flags = BTreeMap::new();
    ensure!(
        CLIENTS.contains(&client)
            && trial["status"] == "complete"
            && trial["suite"] == digest(cases)
            && trial["skills"] == json!(hashes(pack)),
        "trial does not match catalog"
    );
    let probe_ids: BTreeSet<_> = probes().into_iter().map(|v| v.0).collect();
    for section in ["selection", "probes"] {
        let rows = trial[section].as_array().context("missing trial cases")?;
        ensure!(!rows.is_empty(), "empty trial");
        for row in rows {
            let id = text(row, "id")?;
            ensure!(
                expected.get(id).is_some_and(|v| row["expected"] == *v)
                    && probe_ids.contains(id) == (section == "probes"),
                "unexpected case"
            );
            let ok = if section == "selection" {
                row["selected"] == row["expected"]
            } else {
                ensure!(row["response"] == true, "missing response");
                let pair = [row["activation_match"] == true, row["marker"] == true];
                flags.insert(id, pair);
                pair.iter().all(|v| *v)
            };
            ensure!(scores.insert(id, ok).is_none(), "duplicate case");
        }
    }
    ensure!(scores.len() == expected.len(), "incomplete trial");
    Ok(
        json!({"client":client,"date":day.to_string(),"suite":trial["suite"],"skills":trial["skills"],"scores":scores,"probes":flags}),
    )
}
fn audit(pack: &Pack, cases: &Cases, evidence: &[Value], today: NaiveDate) -> Result<Value> {
    let mut findings: Vec<Finding> = vec![];
    let mut stats = BTreeMap::new();
    let mut profiles = vec![];
    let words = Regex::new("[a-z0-9]+")?;
    let refs = Regex::new(r"(?:tools|scripts|examples|docs|eval)/[a-zA-Z0-9_./-]+")?;
    for (name, (folder, _)) in pack {
        let body = fs::read_to_string(folder.join("SKILL.md"))?;
        let desc: String = serde_json::from_str(
            body.lines()
                .nth(2)
                .and_then(|v| v.strip_prefix("description: "))
                .context("missing description")?,
        )?;
        let tokens = |part: &str| {
            words
                .find_iter(&part.to_lowercase())
                .map(|m| m.as_str().to_string())
                .collect::<BTreeSet<_>>()
        };
        let profile = [
            tokens(&desc),
            tokens(
                body.splitn(3, "---")
                    .nth(2)
                    .context("missing frontmatter")?,
            ),
        ];
        let base = folder
            .parent()
            .and_then(Path::parent)
            .context("missing root")?;
        let references: BTreeSet<_> = refs
            .find_iter(&body)
            .filter(|m| {
                body[..m.start()]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !c.is_alphanumeric() && !matches!(c, '_' | '/' | '.' | '-'))
            })
            .map(|m| m.as_str())
            .collect();
        for item in references {
            let p = base.join(item.trim_end_matches('.'));
            if !p.is_file() || !p.canonicalize().is_ok_and(|v| v == p) {
                findings.push(("missing".into(), name.clone(), item.into()));
            }
        }
        profiles.push((name, profile));
    }
    for (i, (a, first)) in profiles.iter().enumerate() {
        for (b, second) in profiles.iter().skip(i + 1) {
            let score = first
                .iter()
                .zip(second)
                .map(|(x, y)| {
                    if x.is_empty() || y.is_empty() {
                        0.
                    } else {
                        x.intersection(y).count() as f64 / x.union(y).count() as f64
                    }
                })
                .fold(0., f64::max);
            if score >= 0.8 {
                findings.push((
                    "overlap".into(),
                    a.to_string(),
                    format!("{b} ({:.0}%)", score * 100.),
                ));
            }
        }
    }
    let mapping = mapping(cases);
    let probes: BTreeMap<_, _> = probes().into_iter().map(|(k, _, _, m)| (k, m)).collect();
    for rec in evidence {
        let client = text(rec, "client")?;
        ensure!(
            CLIENTS.contains(&client) && !stats.contains_key(client),
            "invalid client"
        );
        let age = today
            .signed_duration_since(text(rec, "date")?.parse()?)
            .num_days();
        let scores = rec["scores"].as_object().context("missing scores")?;
        let flags = rec["probes"].as_object().context("missing probes")?;
        ensure!(
            age >= 0 && scores.values().all(Value::is_boolean),
            "invalid scores"
        );
        for (k, v) in flags {
            let pair = v.as_array().context("invalid flags")?;
            ensure!(
                pair.len() == 2
                    && pair.iter().all(Value::is_boolean)
                    && scores.get(k) == Some(&json!(pair.iter().all(|b| b == true))),
                "invalid flags"
            )
        }
        if age > 30
            || rec["skills"] != json!(hashes(pack))
            || rec["suite"] != digest(cases)
            || scores.keys().collect::<BTreeSet<_>>() != mapping.keys().collect()
            || flags.keys().collect::<BTreeSet<_>>() != probes.keys().collect()
        {
            stats.insert(client, json!({"status":"stale"}));
            findings.push((
                "refresh".into(),
                client.into(),
                "older than 30 days or catalog mismatch".into(),
            ));
            continue;
        }
        stats.insert(client,json!({"status":"measured","passed":scores.values().filter(|v|*v==true).count(),"total":scores.len()}));
        for (k, ok) in scores {
            if ok == true {
                continue;
            }
            let detail = format!("{client} / {k}");
            let (kind, detail) = match flags.get(k) {
                None => ("miss", detail),
                Some(v) if v[0] == false => ("activation", detail),
                Some(_) => ("marker", format!("{detail} / expected {}", probes[k])),
            };
            findings.push((kind.into(), mapping[k].clone(), detail));
        }
    }
    if stats.is_empty() {
        findings.push((
            "refresh".into(),
            "catalog".into(),
            "no reviewed trial".into(),
        ));
    }
    findings.sort();
    Ok(
        json!({"skills":pack.len(),"clients":stats,"unmeasured":CLIENTS.iter().filter(|c|!stats.contains_key(**c)).collect::<Vec<_>>(),"findings":findings,"usage":"unmeasured"}),
    )
}
fn render(report: &Value) -> Result<String> {
    let mut lines = vec![
        "# Skill review".into(),
        "".into(),
        format!(
            "Reviewed {} skills. Field usage is unmeasured.",
            report["skills"]
        ),
        "".into(),
    ];
    for (k, v) in report["clients"].as_object().context("missing clients")? {
        let result = if v["status"] == "stale" {
            "stale".into()
        } else {
            format!("{}/{} synthetic cases", v["passed"], v["total"])
        };
        lines.push(format!("- {k} — {result}"));
    }
    for k in report["unmeasured"].as_array().context("missing clients")? {
        lines.push(format!(
            "- {} — unmeasured",
            k.as_str().context("missing client name")?
        ))
    }
    lines.extend(["".into(), "## Proposed changes".into(), "".into()]);
    let findings: Vec<Finding> = serde_json::from_value(report["findings"].clone())?;
    let actions: BTreeMap<String, String> =
        serde_json::from_str(include_str!("../audit-actions.json"))?;
    if findings.is_empty() {
        lines.push("No changes suggested by the current checks.".into())
    }
    for (kind, name, detail) in findings {
        lines.push(format!(
            "- [ ] `{name}` · {kind} · `{detail}` — {}",
            actions.get(&kind).context("unknown finding")?
        ));
    }
    lines.extend([
        "".into(),
        "Review the evidence before editing any skill. Reject any regression in the paired trial."
            .into(),
        "See [the evaluation guide](skills.md).".into(),
        "".into(),
    ]);
    Ok(lines.join("\n"))
}
#[derive(Parser)]
struct Args {
    #[arg(long)]
    skyvektor: Option<PathBuf>,
    #[arg(long)]
    output: Option<PathBuf>,
    #[arg(long)]
    capture: Option<PathBuf>,
    #[arg(long)]
    measured: Option<NaiveDate>,
}
fn main() -> Result<()> {
    let args = Args::parse();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let sky = args
        .skyvektor
        .context("required --skyvektor")?
        .canonicalize()?;
    let mut pack = catalog(&root, "amk")?;
    let extra = catalog(&sky, "skyvektor")?;
    let mut routes = cases(&root, "amk", &pack)?;
    routes.extend(cases(&sky, "skyvektor", &extra)?);
    pack.extend(extra);
    let dir = args
        .output
        .unwrap_or_else(|| root.join("target/skill-audit"));
    fs::create_dir_all(&dir)?;
    let today = Utc::now().date_naive();
    if let Some(path) = args.capture {
        let day = args
            .measured
            .context("original measurement date required")?;
        ensure!(day <= today, "future measurement");
        let v = capture(&read(&path)?, &pack, &routes, day)?;
        let out = dir.join(format!("{}.json", text(&v, "client")?));
        fs::write(&out, format!("{}\n", serde_json::to_string_pretty(&v)?))?;
        println!("{}", out.display());
    } else {
        let mut evidence = vec![];
        for entry in fs::read_dir(root.join("eval/skill-evidence"))? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "json") {
                evidence.push(read(&path)?);
            }
        }
        let report = audit(&pack, &routes, &evidence, today)?;
        let body = render(&report)?;
        fs::write(
            dir.join("report.json"),
            format!("{}\n", serde_json::to_string_pretty(&report)?),
        )?;
        fs::write(dir.join("review.md"), &body)?;
        print!("{body}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_redacts_and_audit_checks_age_probes_paths_and_hashes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let folder = root.join("skills/amk-guide");
        fs::create_dir_all(&folder)?;
        let body = "---\nname: amk-guide\ndescription: \"Check scope\"\n---\nUse tools/missing.py";
        fs::write(folder.join("SKILL.md"), body)?;
        let pack: Pack = [("amk-guide".into(), (folder, "a".into()))].into();
        let routes = vec![("route".into(), "question".into(), "amk-guide".into())];
        let day = "2026-12-29".parse()?;
        let data = json!({"status":"complete","client":"codex","suite":digest(&routes),"skills":{"amk-guide":"a"},"private":"private-marker","selection":[{"id":"route","expected":"amk-guide","selected":"none","passed":true}],"probes":probes().into_iter().map(|(key,_,name,_)|json!({"id":key,"expected":name,"response":true,"marker":true,"activation_match":true})).collect::<Vec<_>>()});
        let sample = capture(&data, &pack, &routes, day)?;
        assert!(!sample.to_string().contains("private-marker"));
        let check = |v: &Value| audit(&pack, &routes, std::slice::from_ref(v), day);
        let report = check(&sample)?;
        assert_eq!(report["clients"]["codex"]["passed"], probes().len());
        assert!(report["unmeasured"]
            .as_array()
            .unwrap()
            .contains(&json!("copilot")));
        assert!(report["findings"].as_array().unwrap().contains(&json!([
            "miss",
            "amk-guide",
            "codex / route"
        ])));
        assert!(render(&report)?.contains("missing.py"));
        fs::create_dir(root.join("tools"))?;
        fs::write(root.join("tools/missing.py"), "")?;
        assert!(!render(&check(&sample)?)?.contains("missing.py"));
        for (field, kind) in [("marker", "marker"), ("activation_match", "activation")] {
            let mut changed = data.clone();
            changed["probes"][0][field] = json!(false);
            let mut rec = capture(&changed, &pack, &routes, day)?;
            assert!(check(&rec)?["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r[0] == kind));
            rec["scores"]["lost"] = json!(true);
            assert!(check(&rec).is_err());
        }
        for (k, v) in [
            ("suite", json!("old")),
            ("skills", json!({})),
            ("date", json!("2026-11-28")),
        ] {
            let mut rec = sample.clone();
            rec[k] = v;
            assert_eq!(check(&rec)?["clients"]["codex"], json!({"status":"stale"}));
        }
        let other = root.join("skills/amk-other");
        fs::create_dir(&other)?;
        fs::write(other.join("SKILL.md"), body)?;
        let mut both = pack.clone();
        both.insert("amk-other".into(), (other, "b".into()));
        let empty = audit(&both, &routes, &[], day)?;
        assert!(empty["findings"].as_array().unwrap().contains(&json!([
            "overlap",
            "amk-guide",
            "amk-other (100%)"
        ])));
        assert_eq!(empty["usage"], "unmeasured");
        for (k, v) in [
            ("client", json!("unexpected")),
            ("status", json!("incomplete")),
            ("probes", json!([])),
            ("skills", json!({})),
        ] {
            let mut invalid = data.clone();
            invalid[k] = v;
            assert!(capture(&invalid, &pack, &routes, day).is_err());
        }
        Ok(())
    }
}
