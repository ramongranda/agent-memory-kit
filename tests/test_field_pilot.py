"""Integration tests for the field pilot CLI, using disposable Git and SQLite state."""

import hashlib
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import unittest
import uuid
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "field-pilot.py"


class FieldPilotTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        home = Path(temporary.name)
        self.repo = home / "repo"
        state = home / "state"
        self.env = {**os.environ, "HOME": str(home), "XDG_STATE_HOME": str(state)}
        subprocess.run(["git", "init", "-q", self.repo], env=self.env, check=True)
        repo_id = hashlib.sha256(os.fsencode(self.repo.resolve() / ".git")).hexdigest()
        self.db = (
            state / "agent-memory-kit" / "field-pilots" / repo_id / "observations.db"
        )

    def pilot(self, *args, error=False):
        result = subprocess.run(
            [sys.executable, SCRIPT, "--repo", self.repo, *args],
            env=self.env,
            capture_output=True,
            text=True,
        )
        if error:
            self.assertNotEqual(result.returncode, 0)
            return result.stderr
        self.assertEqual(result.returncode, 0, result.stderr)
        return json.loads(result.stdout)

    def test_migration_preserves_legacy_events(self):
        self.db.parent.mkdir(parents=True)
        events = [
            (str(uuid.uuid4()), "reused", "2020-01-02T09:00:00+00:00"),
            (str(uuid.uuid4()), "no-match", "2020-01-03T11:00:00+00:00"),
        ]
        with sqlite3.connect(self.db) as db:
            db.executescript("""
                CREATE TABLE window (id INTEGER PRIMARY KEY CHECK(id=1), start TEXT, end TEXT);
                CREATE TABLE events (id TEXT PRIMARY KEY, outcome TEXT NOT NULL, observed TEXT NOT NULL);
                INSERT INTO window VALUES (1,'2020-01-01T00:00:00+00:00','2020-01-08T00:00:00+00:00');
            """)
            db.executemany("INSERT INTO events VALUES(?,?,?)", events)
        report = self.pilot("status")
        self.assertEqual(report["period"], 1)
        self.assertEqual(report["observations"], 2)
        self.assertEqual(report["activity_days"], 2)
        self.assertEqual(report["reuse_directions"], {"unattributed": 1})
        self.assertEqual(report["empty_reasons"]["unknown"], 1)
        self.assertEqual(report, self.pilot("status"))
        with sqlite3.connect(self.db) as db:
            saved = db.execute(
                "SELECT id,outcome,observed FROM events WHERE period_id=1"
            ).fetchall()
        self.assertCountEqual(saved, events)

    def test_retry_preserves_first_observation(self):
        self.pilot("start")
        for count, (outcome, flags, alternate) in enumerate(
            [
                ("reused", ["--writer", "codex", "--reader", "copilot"], "other"),
                ("no-match", ["--empty-reason", "budget"], "no_match"),
            ],
            start=1,
        ):
            with self.subTest(outcome=outcome):
                event = ["log", outcome, str(uuid.uuid4())]
                first = self.pilot(*event, *flags)
                self.assertEqual(first["observations"], count)
                self.assertEqual(self.pilot(*event, *flags), first)
                self.assertIn(
                    "already recorded",
                    self.pilot(*event, *flags[:-1], alternate, error=True),
                )
                self.assertEqual(self.pilot("status"), first)
        report = self.pilot("status")
        self.assertEqual(report["reuse_directions"]["codex->copilot"], 1)
        self.assertEqual(report["empty_reasons"]["budget"], 1)

    def test_close_then_next_preserves_report(self):
        self.pilot("start")
        self.pilot(
            "log",
            "reused",
            str(uuid.uuid4()),
            "--writer",
            "codex",
            "--reader",
            "copilot",
        )
        self.pilot("log", "no-match", str(uuid.uuid4()), "--empty-reason", "budget")
        with sqlite3.connect(self.db) as db:
            db.execute(
                "UPDATE periods SET start='2020-01-01T00:00:00+00:00', end='2020-01-08T00:00:00+00:00'"
            )
            db.execute("UPDATE events SET observed='2020-01-02T09:00:00+00:00'")
        closed = self.pilot("close")
        self.assertEqual(closed["status"], "closed")
        self.assertEqual(closed["observations"], 2)
        archive = self.db.with_name("report.json")
        raw = archive.read_bytes()
        self.assertEqual(json.loads(raw), closed)
        new = self.pilot("next")
        self.assertEqual(
            (new["period"], new["status"], new["observations"], new["activity_days"]),
            (2, "active", 0, 0),
        )
        for field in ("counts", "empty_reasons", "reuse_directions"):
            self.assertFalse(any(new[field].values()))
        self.pilot("log", "reused", str(uuid.uuid4()))
        self.assertEqual(self.pilot("status", "--period", "1"), closed)
        self.assertEqual(archive.read_bytes(), raw)


if __name__ == "__main__":
    unittest.main()
