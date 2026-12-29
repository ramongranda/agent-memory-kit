use anyhow::{bail, ensure, Context, Result};
use chrono::{DateTime, Days, SecondsFormat, Utc};
use clap::{Args, Parser, Subcommand};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use uuid::Uuid;

const OUTCOMES: &[&str] = &["reused", "obsolete", "repeated-correction", "no-match"];
const REASONS: &[&str] = &["scope_empty", "no_match", "budget", "unknown"];

#[derive(Parser)]
struct Cli {
    #[arg(long, default_value = ".")]
    repo: PathBuf,
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    Start,
    Next,
    Close,
    Status {
        #[arg(long)]
        period: Option<i64>,
    },
    History {
        #[arg(long, default_value_t = 12)]
        limit: i64,
        #[arg(long)]
        before: Option<i64>,
    },
    Log(Event),
}
#[derive(Args)]
struct Event {
    #[arg(value_parser=["reused","obsolete","repeated-correction","no-match"])]
    outcome: String,
    event_id: Uuid,
    #[arg(long,value_parser=["scope_empty","no_match","budget","unknown"])]
    empty_reason: Option<String>,
    #[arg(long,value_parser=["codex","copilot","other"])]
    writer: Option<String>,
    #[arg(long,value_parser=["codex","copilot","other"])]
    reader: Option<String>,
    #[arg(long)]
    expected_period: Option<i64>,
}

struct Period {
    id: i64,
    start: String,
    end: String,
    finalized: bool,
}
impl Period {
    fn read(row: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            start: row.get(1)?,
            end: row.get(2)?,
            finalized: row.get(3)?,
        })
    }
    fn active(&self, now: DateTime<Utc>) -> Result<bool> {
        Ok(!self.finalized && now < DateTime::parse_from_rfc3339(&self.end)?)
    }
    fn summary(&self, now: DateTime<Utc>) -> Result<Value> {
        Ok(
            json!({"period":self.id,"start":self.start,"end":self.end,"finalized":self.finalized,
        "status":if self.active(now)? {"active"}else{"closed"}}),
        )
    }
}
fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS periods(id INTEGER PRIMARY KEY,start TEXT NOT NULL,end TEXT NOT NULL,finalized INTEGER NOT NULL DEFAULT 0);
    CREATE TABLE IF NOT EXISTS events(id TEXT PRIMARY KEY,outcome TEXT NOT NULL,observed TEXT NOT NULL,period_id INTEGER NOT NULL REFERENCES periods(id));")?;
    if db.table_exists(None, "window")? {
        db.execute_batch(
            "INSERT INTO periods(id,start,end) SELECT id,start,end FROM window;
        ALTER TABLE events ADD COLUMN period_id INTEGER NOT NULL DEFAULT 1; DROP TABLE window;",
        )?;
    }
    for column in ["empty_reason", "writer", "reader"] {
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('events') WHERE name=?1)",
            [column],
            |r| r.get(0),
        )?;
        if !exists {
            db.execute(&format!("ALTER TABLE events ADD COLUMN {column} TEXT"), [])?;
        }
    }
    db.execute(
        "CREATE INDEX IF NOT EXISTS events_by_period ON events(period_id)",
        [],
    )?;
    Ok(())
}
fn period(db: &Connection, id: Option<i64>) -> Result<Option<Period>> {
    Ok(db.query_row("SELECT id,start,end,finalized FROM periods WHERE ?1 IS NULL OR id=?1 ORDER BY id DESC LIMIT 1",[id],Period::read).optional()?)
}
fn report(db: &Connection, p: &Period, now: DateTime<Utc>) -> Result<Value> {
    let mut result = p.summary(now)?;
    for (field,keys,sql) in [
        ("counts",OUTCOMES,"SELECT outcome,count(*) FROM events WHERE period_id=?1 GROUP BY outcome"),
        ("empty_reasons",REASONS,"SELECT coalesce(empty_reason,'unknown'),count(*) FROM events WHERE period_id=?1 AND outcome='no-match' GROUP BY 1"),
        ("reuse_directions",&["unattributed"][..],"SELECT CASE WHEN writer IS NULL AND reader IS NULL THEN 'unattributed' ELSE coalesce(writer,'unknown')||'->'||coalesce(reader,'unknown') END,count(*) FROM events WHERE period_id=?1 AND outcome='reused' GROUP BY 1")
    ] {
        let mut counts=json!({});
        for key in keys { counts[key]=json!(0); }
        let mut stmt=db.prepare(sql)?;
        let mut rows=stmt.query([p.id])?;
        while let Some(row)=rows.next()? {counts[row.get::<_,String>(0)?]=json!(row.get::<_,i64>(1)?);}
        result[field]=counts;
    }
    let (observations, days): (i64, i64) = db.query_row(
        "SELECT count(*),count(DISTINCT date(observed)) FROM events WHERE period_id=?1",
        [p.id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    result["observations"] = json!(observations);
    result["activity_days"] = json!(days);
    Ok(result)
}
fn history(db: &Connection, now: DateTime<Utc>, limit: i64, before: Option<i64>) -> Result<Value> {
    let mut stmt=db.prepare("SELECT id,start,end,finalized,(SELECT count(*) FROM events WHERE period_id=periods.id) FROM periods WHERE ?1 IS NULL OR id<?1 ORDER BY id DESC LIMIT ?2")?;
    let mut rows = stmt.query(params![before, limit + 1])?;
    let mut summaries = Vec::new();
    let mut cursor = None;
    while let Some(row) = rows.next()? {
        if summaries.len() == limit as usize {
            cursor = summaries.last().map(|v: &Value| v["period"].clone());
            break;
        }
        let mut summary = Period::read(row)?.summary(now)?;
        summary["observations"] = json!(row.get::<_, i64>(4)?);
        summaries.push(summary);
    }
    Ok(json!({"periods":summaries,"next_before":cursor}))
}
fn stamp(now: DateTime<Utc>) -> String {
    now.to_rfc3339_opts(SecondsFormat::Micros, false)
}
fn record(db: &Connection, e: &Event, p: Period, now: DateTime<Utc>) -> Result<Period> {
    let id = e.event_id.to_string();
    let reason = e.empty_reason.as_deref().filter(|v| *v != "unknown");
    let previous = db
        .query_row(
            "SELECT period_id,outcome,empty_reason,writer,reader FROM events WHERE id=?1",
            [&id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            },
        )
        .optional()?;
    let target = previous.as_ref().map_or(p.id, |v| v.0);
    if let Some((_, outcome, stored_reason, writer, reader)) = &previous {
        ensure!(
            outcome == &e.outcome
                && stored_reason.as_deref() == reason
                && writer == &e.writer
                && reader == &e.reader,
            "event already recorded with different event details"
        );
    }
    if let Some(expected) = e.expected_period {
        ensure!(
            expected == target,
            "expected period {expected}, observation belongs to period {target}"
        );
    }
    if previous.is_some() {
        return period(db, Some(target))?.context("unknown observation period");
    }
    ensure!(p.active(now)?, "observation window has ended");
    db.execute("INSERT INTO events(id,outcome,observed,period_id,empty_reason,writer,reader) VALUES(?,?,?,?,?,?,?)",params![id,e.outcome,stamp(now),p.id,reason,e.writer,e.reader])?;
    Ok(p)
}
fn transact(db: &Connection, action: &Action, folder: &Path, now: DateTime<Utc>) -> Result<Value> {
    initialize(db)?;
    if let Action::History { limit, before } = action {
        return history(db, now, *limit, *before);
    }
    let mut current = period(db, None)?;
    let open = match (action, &current) {
        (Action::Start, None) => true,
        (Action::Next, Some(p)) if p.finalized => true,
        (Action::Next, Some(p)) if p.id == 1 || !p.active(now)? => {
            bail!("close the completed period before starting the next one")
        }
        _ => false,
    };
    if open {
        db.execute(
            "INSERT INTO periods(start,end) VALUES(?,?)",
            params![stamp(now), stamp(now + Days::new(7))],
        )?;
        current = period(db, None)?;
    }
    if let Action::Status { period: Some(id) } = action {
        current = period(db, Some(*id))?;
    }
    let mut p = current.context("unknown observation period")?;
    if let Action::Log(e) = action {
        p = record(db, e, p, now)?;
    }
    if matches!(action, Action::Close) {
        ensure!(!p.active(now)?, "observation window still active");
        db.execute("UPDATE periods SET finalized=1 WHERE id=?1", [p.id])?;
        p.finalized = true;
    }
    let value = report(db, &p, now)?;
    if matches!(action, Action::Close) {
        let tmp = folder.join("report.tmp");
        fs::write(&tmp, format!("{}\n", serde_json::to_string_pretty(&value)?))?;
        fs::rename(tmp, folder.join("report.json"))?;
    }
    Ok(value)
}
fn run(cli: Cli) -> Result<Value> {
    match &cli.action {
        Action::Log(e) => {
            ensure!(
                e.outcome == "reused" || (e.writer.is_none() && e.reader.is_none()),
                "--writer and --reader apply only to reused"
            );
            ensure!(
                e.outcome == "no-match" || e.empty_reason.is_none(),
                "--empty-reason applies only to no-match"
            );
        }
        Action::History { limit, .. } => ensure!(
            (1..=100).contains(limit),
            "--limit must be between 1 and 100"
        ),
        _ => (),
    }
    let git = Command::new("git")
        .arg("-C")
        .arg(cli.repo)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()?;
    ensure!(git.status.success(), "git repository unavailable");
    let root = git.stdout.strip_suffix(b"\n").unwrap_or(&git.stdout);
    let state = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .context("missing state directory")?;
    let folder = state
        .join("agent-memory-kit/field-pilots")
        .join(format!("{:x}", Sha256::digest(root)));
    let file = folder.join("observations.db");
    if !matches!(cli.action, Action::Start) && !file.try_exists()? {
        return Ok(json!({"status":"not-started"}));
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)?;
    let mut db = Connection::open(file)?;
    db.busy_timeout(Duration::from_secs(5))?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let value = transact(&tx, &cli.action, &folder, Utc::now())?;
    tx.commit()?;
    Ok(value)
}
fn main() -> Result<()> {
    println!("{}", run(Cli::parse())?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{Arc, Barrier},
        thread,
    };
    use tempfile::TempDir;

    struct Journal {
        dir: TempDir,
        now: DateTime<Utc>,
    }
    impl Journal {
        fn new() -> Result<Self> {
            Ok(Self {
                dir: TempDir::new()?,
                now: Utc::now(),
            })
        }
        fn call(&self, args: &[&str], days: i64) -> Result<Value> {
            let cli = Cli::try_parse_from(std::iter::once("pilot").chain(args.iter().copied()))?;
            let mut db = Connection::open(self.dir.path().join("observations.db"))?;
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let report = transact(
                &tx,
                &cli.action,
                self.dir.path(),
                self.now + chrono::Duration::days(days),
            )?;
            tx.commit()?;
            Ok(report)
        }
    }
    const EVENT: &str = "908ccf48-960a-40c4-8e88-755a6c45f489";
    #[test]
    fn periods_retries_history_and_clock_rollback() -> Result<()> {
        let j = Journal::new()?;
        j.call(&["start"], 0)?;
        let log = [
            "log",
            "reused",
            EVENT,
            "--writer",
            "codex",
            "--reader",
            "copilot",
            "--expected-period",
            "1",
        ];
        let initial = j.call(&log, 1)?;
        assert_eq!(initial["reuse_directions"]["codex->copilot"], 1);
        assert_eq!(initial, j.call(&log, 1)?);
        assert!(j.call(&["close"], 1).is_err());
        assert_eq!(j.call(&log, 8)?["status"], "closed");
        let archive = j.call(&["close"], 8)?;
        assert_eq!(j.call(&["status"], 2)?, archive);
        assert_eq!(j.call(&["history"], 2)?["periods"][0]["status"], "closed");
        let new_id = "eaa14aba-88bc-4b38-833b-80bd1dcb47e0";
        assert!(j.call(&["log", "obsolete", new_id], 2).is_err());
        let next = j.call(&["next"], 8)?;
        assert_eq!(next, j.call(&["next"], 8)?);
        assert!(j
            .call(&["log", "obsolete", new_id, "--expected-period", "1"], 8)
            .is_err());
        assert_eq!(j.call(&log, 8)?, archive);
        assert!(j.call(&["log", "obsolete", EVENT], 8).is_err());
        assert_eq!(next, j.call(&["status"], 8)?);
        assert_eq!(j.call(&["history", "--limit", "1"], 8)?["next_before"], 2);
        assert_eq!(
            j.call(&["history", "--before", "2"], 8)?["periods"][0]["period"],
            1
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(j.dir.path().join("report.json"))?)?,
            archive
        );
        Ok(())
    }
    #[test]
    fn legacy_journal_and_unknown_reason() -> Result<()> {
        let j = Journal::new()?;
        let db = Connection::open(j.dir.path().join("observations.db"))?;
        db.execute_batch("CREATE TABLE window(id INTEGER PRIMARY KEY,start TEXT,end TEXT);
        CREATE TABLE events(id TEXT PRIMARY KEY,outcome TEXT NOT NULL,observed TEXT NOT NULL);
        INSERT INTO window VALUES(1,'2020-01-01T00:00:00+00:00','2020-01-08T00:00:00+00:00');
        INSERT INTO events VALUES('old','no-match','2020-01-01T11:00:00+00:00'),('another','reused','2020-01-02T00:00:00+00:00');")?;
        let first = j.call(&["status"], 0)?;
        assert_eq!(first["activity_days"], 2);
        assert_eq!(first["empty_reasons"]["unknown"], 1);
        assert_eq!(first["reuse_directions"]["unattributed"], 1);
        assert_eq!(j.call(&["status"], 0)?, first);
        Ok(())
    }
    fn race(j: &Journal, left: &[&str], right: &[&str], days: i64) -> Vec<Result<Value>> {
        let gate = Arc::new(Barrier::new(2));
        thread::scope(|scope| {
            [left, right]
                .into_iter()
                .map(|args| {
                    let gate = gate.clone();
                    scope.spawn(move || {
                        gate.wait();
                        j.call(args, days)
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect()
        })
    }
    #[test]
    fn concurrent_clients_preserve_one_event_and_successor() -> Result<()> {
        let j = Journal::new()?;
        j.call(&["start"], 0)?;
        let log = ["log", "no-match", EVENT, "--empty-reason", "budget"];
        for r in race(&j, &log, &log, 1) {
            assert_eq!(r?["empty_reasons"]["budget"], 1);
        }
        let id = "eaa14aba-88bc-4b38-833b-80bd1dcb47e0";
        let results = race(
            &j,
            &["log", "reused", id, "--reader", "codex"],
            &["log", "reused", id, "--reader", "copilot"],
            1,
        );
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert_eq!(j.call(&["close"], 8)?["observations"], 2);
        for r in race(&j, &["next"], &["next"], 8) {
            assert_eq!(r?["period"], 2);
        }
        Ok(())
    }
}
