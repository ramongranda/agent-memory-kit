//! Resolve one scoped decision at two points in time from JSON on stdin.
mod backend;
mod backup;
mod binding;
mod brief;
#[cfg(debug_assertions)]
mod brief_eval;
mod client_profile;
mod launcher;
mod maintenance;
mod mcp;
mod passages;
mod patterns;
mod publication;
mod record;
mod revisions;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};

type Instant = DateTime<Utc>;

#[derive(Deserialize)]
struct Request {
    scope: String,
    key: String,
    valid_at: Instant,
    known_at: Instant,
    revisions: Vec<Revision>,
    #[serde(default)]
    include_next_start: bool,
    range_end: Option<Instant>,
    limit: Option<usize>,
    resume_at: Option<Instant>,
}

#[derive(Deserialize)]
struct Revision {
    id: String,
    scope: String,
    key: String,
    recorded_at: Instant,
    valid_from: Instant,
    valid_to: Option<Instant>,
    text: String,
    source: String,
    #[serde(default)]
    supersedes: Vec<String>,
}

type History<'a> = HashMap<&'a str, &'a Revision>;

fn history(request: &Request) -> Result<History<'_>, &'static str> {
    let mut history = HashMap::new();
    for rev in &request.revisions {
        if rev.scope != request.scope
            || rev.key != request.key
            || rev.recorded_at > request.known_at
        {
            continue;
        }
        if rev.id.is_empty()
            || rev.source.is_empty()
            || rev.text.is_empty()
            || rev.valid_to.is_some_and(|end| end <= rev.valid_from)
            || history.insert(rev.id.as_str(), rev).is_some()
        {
            return Err("invalid or duplicate revision");
        }
    }
    for rev in history.values() {
        for parent in &rev.supersedes {
            let previous = history.get(parent.as_str()).ok_or("missing predecessor")?;
            if previous.recorded_at >= rev.recorded_at {
                return Err("predecessors must have an earlier recording time");
            }
        }
    }
    Ok(history)
}

fn state_at(history: &History, at: Instant) -> Value {
    let active: Vec<_> = history
        .values()
        .copied()
        .filter(|rev| rev.valid_from <= at && rev.valid_to.is_none_or(|end| at < end))
        .collect();
    let mut removed = HashSet::new();
    let mut ancestors: Vec<_> = active.iter().flat_map(|rev| &rev.supersedes).collect();
    while let Some(id) = ancestors.pop() {
        if removed.insert(id.as_str()) {
            ancestors.extend(&history[id.as_str()].supersedes);
        }
    }
    let mut applicable: Vec<_> = active
        .into_iter()
        .filter(|r| !removed.contains(r.id.as_str()))
        .collect();
    applicable.sort_by_key(|r| &r.id);
    match applicable.as_slice() {
        [] => json!({"status":"empty"}),
        [r] => json!({"status":"ok","text":r.text,"source":r.source,"revision":r.id}),
        branches => {
            json!({"status":"conflict","revisions":branches.iter().map(|r| &r.id).collect::<Vec<_>>()})
        }
    }
}

fn timeline(
    history: &History,
    start: Instant,
    end: Instant,
    limit: Option<usize>,
    resume_at: Option<Instant>,
) -> Result<Value, &'static str> {
    if end <= start {
        return Err("end must follow start");
    }
    if limit == Some(0) {
        return Err("limit must be positive");
    }
    if resume_at.is_some_and(|at| at <= start || at >= end) {
        return Err("continuation outside interval");
    }
    let start = resume_at.unwrap_or(start);
    let mut boundaries = BTreeSet::from([start, end]);
    for revision in history.values() {
        for instant in [Some(revision.valid_from), revision.valid_to]
            .into_iter()
            .flatten()
        {
            if start < instant && instant < end {
                boundaries.insert(instant);
            }
        }
    }
    let mut segments: Vec<Value> = Vec::new();
    let mut previous = Value::Null;
    let points: Vec<_> = boundaries.into_iter().collect();
    for pair in points.windows(2) {
        let state = state_at(history, pair[0]);
        if let Some(last) = segments.last_mut() {
            if previous == state {
                last["end"] = json!(pair[1]);
                continue;
            }
        }
        if Some(segments.len()) == limit {
            return Ok(json!({"segments": segments, "next_start": pair[0]}));
        }
        previous = state.clone();
        let mut segment = state;
        segment["start"] = json!(pair[0]);
        segment["end"] = json!(pair[1]);
        segments.push(segment);
    }
    let mut result = json!({"segments": segments});
    if limit.is_some() {
        result["next_start"] = Value::Null;
    }
    Ok(result)
}

fn resolve(request: &Request, range: bool) -> Result<Value, &'static str> {
    let history = history(request)?;
    if range {
        return timeline(
            &history,
            request.valid_at,
            request.range_end.ok_or("end required")?,
            request.limit,
            request.resume_at,
        );
    }
    let mut result = state_at(&history, request.valid_at);
    if request.include_next_start {
        let next = history
            .values()
            .map(|r| r.valid_from)
            .filter(|start| *start > request.valid_at)
            .min();
        result["next_start"] = json!(next);
    }
    Ok(result)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    #[cfg(debug_assertions)]
    if args == ["eval-brief"] {
        crate::brief_eval::run()?;
        return Ok(());
    }
    if args == ["brief-packet"] {
        let input: brief::Candidates = serde_json::from_reader(std::io::stdin().lock())?;
        println!("{}", input.packet());
        return Ok(());
    }
    if args != ["resolve"] && args != ["timeline"] {
        return launcher::dispatch(&args, &std::env::current_exe()?);
    }
    let input: Value = serde_json::from_reader(std::io::stdin().lock())?;
    if args == ["timeline"] && input.get("revisions").is_none() {
        let repo = std::env::current_dir()?;
        let profile = binding::profile(&repo)?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        println!(
            "{}",
            rt.block_on(revisions::one(&profile, &repo, "timeline", &input))?
        );
        return Ok(());
    }
    let request = serde_json::from_value(input)?;
    println!("{}", resolve(&request, args == ["timeline"])?);
    Ok(())
}
