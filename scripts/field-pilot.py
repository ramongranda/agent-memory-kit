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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path.cwd())
    commands = parser.add_subparsers(dest="action", required=True)
    for name in ("start", "status", "close"):
        commands.add_parser(name)
    event = commands.add_parser("log")
    event.add_argument("outcome", choices=OUTCOMES)
    event.add_argument("event_id", type=uuid.UUID)
    args = parser.parse_args()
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
    now = datetime.now(timezone.utc)
    with sqlite3.connect(database) as db:
        db.execute("BEGIN IMMEDIATE")
        db.execute(
            "CREATE TABLE IF NOT EXISTS window (id INTEGER PRIMARY KEY CHECK(id=1), start TEXT, end TEXT)"
        )
        db.execute(
            "CREATE TABLE IF NOT EXISTS events (id TEXT PRIMARY KEY, outcome TEXT NOT NULL, observed TEXT NOT NULL)"
        )
        if args.action == "start":
            db.execute(
                "INSERT OR IGNORE INTO window VALUES(1,?,?)",
                (now.isoformat(), (now + timedelta(days=7)).isoformat()),
            )
        start, end = db.execute("SELECT start,end FROM window").fetchone()
        active = now < datetime.fromisoformat(end)
        if args.action == "log":
            if not active:
                parser.error("observation window has ended")
            previous = db.execute(
                "SELECT outcome FROM events WHERE id=?", (str(args.event_id),)
            ).fetchone()
            if previous and previous[0] != args.outcome:
                parser.error("event already recorded with another outcome")
            db.execute(
                "INSERT OR IGNORE INTO events VALUES(?,?,?)",
                (str(args.event_id), args.outcome, now.isoformat()),
            )
        counts = dict.fromkeys(OUTCOMES, 0)
        counts.update(
            db.execute("SELECT outcome,count(*) FROM events GROUP BY outcome")
        )
        report = dict(
            status="active" if active else "closed",
            start=start,
            end=end,
            observations=sum(counts.values()),
            activity_days=db.execute(
                "SELECT count(DISTINCT date(observed)) FROM events"
            ).fetchone()[0],
            counts=counts,
        )
        if args.action == "close":
            if active:
                parser.error("observation window still active")
            target = folder / "report.json"
            temp = folder / "report.tmp"
            temp.write_text(json.dumps(report, indent=2) + "\n")
            temp.replace(target)
        print(json.dumps(report))


if __name__ == "__main__":
    main()
