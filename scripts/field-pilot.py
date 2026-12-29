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


CLIENTS = ("codex", "copilot", "other")
EMPTY_REASONS = ("scope_empty", "no_match", "budget", "unknown")


def period_active(now, end, finalized):
    return not finalized and now < datetime.fromisoformat(end)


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
    columns = {row[1] for row in db.execute("PRAGMA table_info(events)")}
    for column in ("empty_reason", "writer", "reader"):
        if column not in columns:
            db.execute(f"ALTER TABLE events ADD COLUMN {column} TEXT")
    db.execute("CREATE INDEX IF NOT EXISTS events_by_period ON events(period_id)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path.cwd())
    commands = parser.add_subparsers(dest="action", required=True)
    for name in ("start", "next", "close"):
        commands.add_parser(name)
    commands.add_parser("status").add_argument("--period", type=int)
    history = commands.add_parser("history")
    history.add_argument("--limit", type=int, default=12)
    history.add_argument("--before", type=int, help="only periods below this period number")
    event = commands.add_parser("log")
    event.add_argument("outcome", choices=OUTCOMES)
    event.add_argument("event_id", type=uuid.UUID)
    event.add_argument("--empty-reason", choices=EMPTY_REASONS)
    event.add_argument("--expected-period", type=int, help="require this observation period")
    event.add_argument("--writer", choices=CLIENTS)
    event.add_argument("--reader", choices=CLIENTS)
    args = parser.parse_args()
    if args.action == "history" and not 1 <= args.limit <= 100:
        parser.error("--limit must be between 1 and 100")
    if args.action == "log" and (args.writer or args.reader) and args.outcome != "reused":
        parser.error("--writer and --reader apply only to reused")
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
        if args.action == "history":
            rows = db.execute(
                "SELECT id, start, end, finalized, "
                "(SELECT count(*) FROM events WHERE period_id = periods.id) "
                "FROM periods WHERE (? IS NULL OR id < ?) ORDER BY id DESC LIMIT ?",
                (args.before, args.before, args.limit + 1),
            ).fetchall()
            periods = [
                dict(period=number, start=start, end=end, finalized=bool(finalized),
                     status="active" if period_active(now, end, finalized) else "closed",
                     observations=count)
                for number, start, end, finalized, count in rows[:args.limit]
            ]
            cursor = periods[-1]["period"] if len(rows) > args.limit else None
            print(json.dumps(dict(periods=periods, next_before=cursor)))
            return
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
        requested_period = args.period if args.action == "status" else None
        if args.action == "log":
            event_id = str(args.event_id)
            reason = None if args.empty_reason == "unknown" else args.empty_reason
            details = (args.outcome, reason, args.writer, args.reader)
            previous = db.execute(
                "SELECT period_id,outcome,empty_reason,writer,reader FROM events WHERE id=?",
                (event_id,),
            ).fetchone()
            if previous:
                if previous[1:] != details:
                    parser.error("event already recorded with different event details")
                requested_period = previous[0]
        if requested_period is not None:
            period = db.execute(
                "SELECT id,start,end,finalized FROM periods WHERE id=?", (requested_period,)
            ).fetchone()
        if not period:
            parser.error("unknown observation period")
        period_id, start, end, finalized = period
        if args.action == "log" and args.expected_period not in (None, period_id):
            parser.error(f"expected period {args.expected_period}, observation belongs to period {period_id}")
        active = period_active(now, end, finalized)
        if args.action == "log" and requested_period is None:
            if not active:
                parser.error("observation window has ended")
            db.execute(
                "INSERT INTO events(id,observed,period_id,outcome,empty_reason,writer,reader) VALUES(?,?,?,?,?,?,?)",
                (event_id, now.isoformat(), period_id, *details),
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
        reuse_directions = {"unattributed": 0}
        for writer, reader, count in db.execute(
            "SELECT writer, reader, count(*) FROM events "
            "WHERE period_id=? AND outcome='reused' GROUP BY writer, reader",
            (period_id,),
        ):
            direction = f"{writer or 'unknown'}->{reader or 'unknown'}" if writer or reader else "unattributed"
            reuse_directions[direction] = count
        report = dict(
            period=period_id,
            finalized=bool(finalized),
            status="active" if active else "closed",
            start=start,
            end=end,
            observations=sum(counts.values()),
            activity_days=db.execute(
                "SELECT count(DISTINCT date(observed)) FROM events WHERE period_id=?", (period_id,)
            ).fetchone()[0],
            counts=counts,
            empty_reasons=empty_reasons,
            reuse_directions=reuse_directions,
        )
        if args.action == "close":
            if active:
                parser.error("observation window still active")
            db.execute("UPDATE periods SET finalized=1 WHERE id=?", (period_id,))
            report["finalized"] = True
            target = folder / "report.json"
            temp = folder / "report.tmp"
            temp.write_text(json.dumps(report, indent=2) + "\n")
            temp.replace(target)
        print(json.dumps(report))


if __name__ == "__main__":
    main()
