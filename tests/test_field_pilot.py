"""Integration tests for the field pilot CLI, using disposable Git and SQLite state."""

import hashlib
import json
import os
import select
import sqlite3
import subprocess
import sys
import tempfile
import unittest
import uuid
from contextlib import ExitStack
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "field-pilot.py"


# Pause each independent CLI process at the transaction boundary. The parent
# releases both only after both have reached SQLite, with no timing sleeps.
GATED_CLI = """
import runpy, sqlite3, sys

connect = sqlite3.connect
def gated_connect(*args, **kwargs):
    db = connect(*args, **kwargs)
    def wait_for_peer(sql):
        if sql.startswith("BEGIN"):
            print("ready", flush=True)
            sys.stdin.readline()
    db.set_trace_callback(wait_for_peer)
    return db
sqlite3.connect = gated_connect
sys.argv = sys.argv[1:]
runpy.run_path(sys.argv[0], run_name="__main__")
"""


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

    def simultaneous(self, left, right):
        with ExitStack() as stack:
            children = []
            for args in (left, right):
                child = stack.enter_context(
                    subprocess.Popen(
                        [
                            sys.executable,
                            "-c",
                            GATED_CLI,
                            SCRIPT,
                            "--repo",
                            self.repo,
                            *args,
                        ],
                        env=self.env,
                        stdin=subprocess.PIPE,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.PIPE,
                        text=True,
                    )
                )
                stack.callback(child.kill)
                children.append(child)
            for child in children:
                self.assertTrue(
                    select.select([child.stdout], [], [], 10)[0],
                    "CLI did not reach transaction",
                )
                self.assertEqual(child.stdout.readline(), "ready\n")
            for child in children:
                child.stdin.write("go\n")
                child.stdin.flush()
            results = []
            for child in children:
                stdout, stderr = child.communicate(timeout=10)
                results.append(
                    subprocess.CompletedProcess(
                        child.args, child.returncode, stdout, stderr
                    )
                )
            return results

    def test_concurrent_identical_events_count_once(self):
        self.pilot("start")
        event = [
            "log",
            "reused",
            str(uuid.uuid4()),
            "--writer",
            "codex",
            "--reader",
            "copilot",
        ]
        results = self.simultaneous(event, event)
        final = self.pilot("status")
        for result in results:
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout), final)
        self.assertEqual(final["observations"], 1)
        self.assertEqual(
            final["reuse_directions"], {"unattributed": 0, "codex->copilot": 1}
        )

    def test_concurrent_different_readers_preserve_winner(self):
        self.pilot("start")
        event = ["log", "reused", str(uuid.uuid4()), "--writer", "codex", "--reader"]
        readers = ("copilot", "other")
        results = self.simultaneous(event + [readers[0]], event + [readers[1]])
        self.assertCountEqual([r.returncode for r in results], [0, 2])
        final = self.pilot("status")
        for reader, result in zip(readers, results):
            if result.returncode:
                self.assertIn("already recorded", result.stderr)
            else:
                self.assertEqual(json.loads(result.stdout), final)
                self.assertEqual(
                    final["reuse_directions"],
                    {"unattributed": 0, f"codex->{reader}": 1},
                )
        self.assertEqual(final["observations"], 1)

    def test_concurrent_next_opens_one_period(self):
        self.pilot("start")
        self.pilot("log", "reused", str(uuid.uuid4()))
        self.expire_period()
        closed = self.pilot("close")
        archive = self.db.with_name("report.json")
        raw = archive.read_bytes()
        results = self.simultaneous(["next"], ["next"])
        final = self.pilot("status")
        for result in results:
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout), final)
        self.assertEqual(
            (final["period"], final["status"], final["observations"]), (2, "active", 0)
        )
        self.assertEqual(self.pilot("status", "--period", "1"), closed)
        self.assertEqual(archive.read_bytes(), raw)
        with sqlite3.connect(self.db) as db:
            self.assertEqual(
                db.execute("SELECT COUNT(*) FROM periods").fetchone()[0], 2
            )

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

    def test_late_retry_reports_original_period(self):
        self.pilot("start")
        event = ["log", "reused", str(uuid.uuid4()), "--writer", "codex"]
        self.pilot(*event)
        self.expire_period()
        self.assertEqual(self.pilot(*event), self.pilot("status"))
        closed = self.pilot("close")
        self.assertEqual(self.pilot(*event), closed)
        successor = self.pilot("next")
        self.assertEqual(self.pilot(*event), closed)
        self.assertIn("already recorded", self.pilot(*event, "--reader", "other", error=True))
        self.assertEqual(self.pilot("status"), successor)
        self.assertEqual(json.loads(self.db.with_name("report.json").read_text()), closed)

    def test_expected_period_guards_new_events_and_retries(self):
        self.pilot("start")
        event = ["log", "reused", str(uuid.uuid4())]
        self.pilot(*event, "--expected-period", "1")
        self.expire_period()
        archived = self.pilot("close")
        successor = self.pilot("next")
        late = ["log", "obsolete", str(uuid.uuid4())]
        self.assertIn("expected period 1", self.pilot(*late, "--expected-period", "1", error=True))
        self.assertEqual(self.pilot(*event, "--expected-period", "1"), archived)
        self.assertIn("expected period 2", self.pilot(*event, "--expected-period", "2", error=True))
        self.assertEqual(self.pilot("status"), successor)
        self.assertEqual(self.pilot(*late, "--expected-period", "2")["observations"], 1)

    def expire_period(self):
        with sqlite3.connect(self.db) as db:
            db.execute(
                "UPDATE periods SET start='2020-01-01T00:00:00+00:00', end='2020-01-08T00:00:00+00:00'"
            )
            db.execute("UPDATE events SET observed='2020-01-02T09:00:00+00:00'")

    def test_finalized_period_stays_closed_after_clock_rollback(self):
        self.pilot("start")
        # Close using a future clock, then resume at the machine's actual time.
        future_close = """
import datetime, runpy, sys
class FutureClock(datetime.datetime):
    @classmethod
    def now(cls, tz=None):
        return super().now(tz) + datetime.timedelta(days=8)
datetime.datetime = FutureClock
sys.argv = sys.argv[1:]
runpy.run_path(sys.argv[0], run_name="__main__")
"""
        result = subprocess.run(
            [sys.executable, "-c", future_close, SCRIPT, "--repo", self.repo, "close"],
            env=self.env, capture_output=True, text=True, check=True,
        )
        archived = json.loads(result.stdout)
        self.assertEqual(self.pilot("status"), archived)
        self.assertEqual(self.pilot("history")["periods"][0]["status"], "closed")
        self.assertIn("ended", self.pilot("log", "reused", str(uuid.uuid4()), error=True))
        self.assertEqual(self.pilot("close"), archived)
        self.assertEqual(self.pilot("next")["period"], 2)
        self.assertEqual(self.pilot("status", "--period", "1"), archived)

    def test_history_before_start_and_page_limits(self):
        self.assertEqual(self.pilot("history"), {"status": "not-started"})
        for limit in ("0", "101"):
            self.assertIn("--limit must be", self.pilot("history", "--limit", limit, error=True))
        self.assertFalse(self.db.exists())

    def test_close_then_next_preserves_report(self):
        self.assertIs(self.pilot("start")["finalized"], False)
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
        self.expire_period()
        expired = self.pilot("status")
        self.assertEqual(expired["status"], "closed")
        self.assertIs(expired["finalized"], False)
        closed = self.pilot("close")
        self.assertIs(closed["finalized"], True)
        self.assertEqual(closed["status"], "closed")
        self.assertEqual(closed["observations"], 2)
        archive = self.db.with_name("report.json")
        raw = archive.read_bytes()
        self.assertEqual(json.loads(raw), closed)
        new = self.pilot("next")
        self.assertIs(new["finalized"], False)
        self.assertEqual(
            (new["period"], new["status"], new["observations"], new["activity_days"]),
            (2, "active", 0, 0),
        )
        page = self.pilot("history", "--limit", "1")
        self.assertEqual(page["next_before"], 2)
        self.assertEqual([row["period"] for row in page["periods"]], [2])
        older = self.pilot("history", "--before", "2")
        self.assertIsNone(older["next_before"])
        summary_fields = ("period", "start", "end", "finalized", "status", "observations")
        self.assertEqual(older["periods"], [{key: closed[key] for key in summary_fields}])
        for field in ("counts", "empty_reasons", "reuse_directions"):
            self.assertFalse(any(new[field].values()))
        self.pilot("log", "reused", str(uuid.uuid4()))
        self.assertEqual(self.pilot("status", "--period", "1"), closed)
        self.assertEqual(archive.read_bytes(), raw)


if __name__ == "__main__":
    unittest.main()
