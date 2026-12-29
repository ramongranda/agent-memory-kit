//! Resolve one scoped decision at two points in time from JSON on stdin.
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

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

fn resolve(request: Request) -> Result<Value, &'static str> {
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
    let active: Vec<_> = history
        .values()
        .copied()
        .filter(|rev| {
            rev.valid_from <= request.valid_at
                && rev.valid_to.is_none_or(|end| request.valid_at < end)
        })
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
    let mut result = match applicable.as_slice() {
        [] => json!({"status":"empty"}),
        [r] => json!({"status":"ok","text":r.text,"source":r.source,"revision":r.id}),
        branches => {
            json!({"status":"conflict","revisions":branches.iter().map(|r| &r.id).collect::<Vec<_>>()})
        }
    };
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
    if std::env::args().skip(1).collect::<Vec<_>>() != ["resolve"] {
        return Err("usage: amk resolve < request.json".into());
    }
    let request = serde_json::from_reader(std::io::stdin().lock())?;
    println!("{}", resolve(request)?);
    Ok(())
}
