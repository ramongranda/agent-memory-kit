use anyhow::{ensure, Result};
use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{fs, path::Path};
#[derive(Deserialize)]
struct Arm {
    total: f64,
    search: f64,
    read: f64,
}
#[derive(Deserialize)]
struct Row {
    family: i64,
    answerable: bool,
    first: String,
    baseline: Arm,
    current: Arm,
}
#[derive(Deserialize)]
struct Input {
    paired_latency_ms: Vec<Row>,
}
fn quantile(mut data: Vec<f64>, p: f64) -> f64 {
    data.sort_by(f64::total_cmp);
    let pos = (data.len() - 1) as f64 * p;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    data[lo] + (pos - lo as f64) * (data[hi] - data[lo])
}
fn p95(rows: &[&Row]) -> (f64, f64) {
    (
        quantile(rows.iter().map(|r| r.baseline.total).collect(), 0.95),
        quantile(rows.iter().map(|r| r.current.total).collect(), 0.95),
    )
}
fn arm(rows: &[&Row]) -> Value {
    if rows.is_empty() {
        return json!({"count":0});
    }
    let (a, b) = p95(rows);
    json!({"count":rows.len(),"p95_ms":{"baseline":a,"current":b},"p95_difference_ms":b-a})
}
pub(super) fn analyze(path: &Path) -> Result<Value> {
    let input: Input = serde_json::from_slice(&fs::read(path)?)?;
    let all: Vec<_> = input.paired_latency_ms.iter().collect();
    for r in &all {
        ensure!(
            matches!(r.first.as_str(), "baseline" | "current")
                && [&r.baseline, &r.current]
                    .into_iter()
                    .all(|a| [a.total, a.search, a.read]
                        .into_iter()
                        .all(|v| v.is_finite() && v >= 0.)),
            "invalid paired observation"
        )
    }
    let (yes, no): (Vec<_>, Vec<_>) = all.iter().copied().partition(|r| r.answerable);
    ensure!(!yes.is_empty(), "answerable rows required");
    let mut groups = IndexMap::<i64, Vec<_>>::new();
    for row in &yes {
        groups.entry(row.family).or_default().push(*row);
    }
    let mut rng = super::rng(20270105);
    let mut estimates = vec![];
    for _ in 0..2000 {
        let mut sample = vec![];
        for _ in 0..groups.len() {
            let i = (super::uniform(&mut rng) * groups.len() as f64) as usize;
            sample.extend_from_slice(groups.get_index(i).unwrap().1);
        }
        let (a, b) = p95(&sample);
        estimates.push(b - a);
    }
    let (a, b) = p95(&yes);
    let mut first = json!({});
    for order in ["baseline", "current"] {
        first[order] = arm(&yes
            .iter()
            .copied()
            .filter(|r| r.first == order)
            .collect::<Vec<_>>());
    }
    Ok(
        json!({"all":arm(&all),"answerable":arm(&yes),"empty":arm(&no),"answerable_analysis":{"count":yes.len(),"p95_difference_ms":b-a,"bootstrap_95_percentile_interval_ms":[quantile(estimates.clone(),0.025),quantile(estimates,0.975)],"median_paired_difference_ms":quantile(yes.iter().map(|r|r.current.total-r.baseline.total).collect(),0.5),"p95_by_first":first,"bootstrap":{"replicates":2000,"seed":20270105,"sampling_unit":"family"}}}),
    )
}
