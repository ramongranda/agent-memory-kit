"""Count verified field observations for one repository over a seven-day window."""

import argparse
import hashlib
import json
import os
import sqlite3
import subprocess
import uuid
from datetime import datetime, timedelta, timezone
from pathlib import Path

OUTCOMES = ("reused", "repeated-correction", "obsolete", "no-match")


EMPTY_REASONS = ("scope_empty", "no_match", "budget", "unknown")


def initialize(db):
    db.execute(
        "CREATE TABLE IF NOT EXISTS periods (id INTEGER PRIMARY KEY, "
        "start TEXT NOT NULL, end TEXT NOT NULL, finalized INTEGER NOT NULL DEFAULT 0)"
    )
    db.execute(
        "CREATE TABLE IF NOT EXISTS events (id TEXT PRIMARY KEY, outcome TEXT NOT NULL, "
        "observed TEXT NOT NULL, period_id INTEGER NOT NULL REFERENCES periods(id))"
    )
    if db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='window'").fetchone():
        db.execute("INSERT INTO periods(id,start,end) SELECT id,start,end FROM window")
        db.execute("ALTER TABLE events ADD COLUMN period_id INTEGER NOT NULL DEFAULT 1")
        db.execute("DROP TABLE window")
    if "empty_reason" not in {row[1] for row in db.execute("PRAGMA table_info(events)")}:
        db.execute("ALTER TABLE events ADD COLUMN empty_reason TEXT")
    db.execute("CREATE INDEX IF NOT EXISTS events_by_period ON events(period_id)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path.cwd())
    commands = parser.add_subparsers(dest="action", required=True)
    for name in ("start", "next", "close"):
        commands.add_parser(name)
    commands.add_parser("status").add_argument("--period", type=int)
    event = commands.add_parser("log")
    event.add_argument("outcome", choices=OUTCOMES)
    event.add_argument("event_id", type=uuid.UUID)
    event.add_argument("--empty-reason", choices=EMPTY_REASONS)
    args = parser.parse_args()
    if args.action == "log" and args.empty_reason is not None and args.outcome != "no-match":
        parser.error("--empty-reason applies only to no-match")
    root = subprocess.check_output(
        [
            "git",
            "-C",
            str(args.repo),
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
        ],
        text=True,
    ).strip()
    state = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state"))
    folder = (
        state
        / "agent-memory-kit/field-pilots"
        / hashlib.sha256(os.fsencode(root)).hexdigest()
    )
    database = folder / "observations.db"
    if args.action != "start" and not database.exists():
        print('{"status":"not-started"}')
        return
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    with sqlite3.connect(database) as db:
        db.execute("BEGIN IMMEDIATE")
        now = datetime.now(timezone.utc)
        initialize(db)
        period = db.execute(
            "SELECT id,start,end,finalized FROM periods ORDER BY id DESC LIMIT 1"
        ).fetchone()
        if args.action == "next" and period and not period[3]:
            # A retry while the successor is active must preserve that period.
            if period[0] == 1 or now >= datetime.fromisoformat(period[2]):
                parser.error("close the completed period before starting the next one")
        if (args.action == "start" and not period) or (args.action == "next" and period and period[3]):
            start = now.isoformat()
            end = (now + timedelta(days=7)).isoformat()
            cursor = db.execute("INSERT INTO periods(start,end) VALUES(?,?)", (start, end))
            period = (cursor.lastrowid, start, end, 0)
        if args.action == "status" and args.period is not None:
            period = db.execute(
                "SELECT id,start,end,finalized FROM periods WHERE id=?", (args.period,)
            ).fetchone()
        if not period:
            parser.error("unknown observation period")
        period_id, start, end, _ = period
        active = now < datetime.fromisoformat(end)
        if args.action == "log":
            if not active:
                parser.error("observation window has ended")
            reason = None if args.empty_reason == "unknown" else args.empty_reason
            previous = db.execute(
                "SELECT outcome,period_id,empty_reason FROM events WHERE id=?", (str(args.event_id),)
            ).fetchone()
            if previous and previous != (args.outcome, period_id, reason):
                parser.error("event already recorded with another outcome, period or reason")
            db.execute(
                "INSERT OR IGNORE INTO events(id,outcome,observed,period_id,empty_reason) VALUES(?,?,?,?,?)",
                (str(args.event_id), args.outcome, now.isoformat(), period_id, reason),
            )
        counts = dict.fromkeys(OUTCOMES, 0)
        counts.update(
            db.execute("SELECT outcome,count(*) FROM events WHERE period_id=? GROUP BY outcome", (period_id,))
        )
        empty_reasons = dict.fromkeys(EMPTY_REASONS, 0)
        empty_reasons.update(db.execute(
            "SELECT COALESCE(empty_reason, 'unknown'), count(*) FROM events "
            "WHERE period_id=? AND outcome='no-match' GROUP BY empty_reason",
            (period_id,),
        ))
        report = dict(
            period=period_id,
            status="active" if active else "closed",
            start=start,
            end=end,
            observations=sum(counts.values()),
            activity_days=db.execute(
                "SELECT count(DISTINCT date(observed)) FROM events WHERE period_id=?", (period_id,)
            ).fetchone()[0],
            counts=counts,
            empty_reasons=empty_reasons,
        )
        if args.action == "close":
            if active:
                parser.error("observation window still active")
            db.execute("UPDATE periods SET finalized=1 WHERE id=?", (period_id,))
            target = folder / "report.json"
            temp = folder / "report.tmp"
            temp.write_text(json.dumps(report, indent=2) + "\n")
            temp.replace(target)
        print(json.dumps(report))


if __name__ == "__main__":
    main()
