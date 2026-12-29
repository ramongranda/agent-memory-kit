import sys
import tempfile
import unittest
from datetime import date, timedelta
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from skill_trials import PROBES, suite_digest
import subprocess
import json

ROOT = Path(__file__).resolve().parents[1]


def native(action, payload):
    proc = subprocess.run(
        ["cargo", "run", "--quiet", "--locked", "-p", "amk-setup", "--bin",
         "amk-skill-audit", "--", "--evaluate", action], cwd=ROOT,
        input=json.dumps(payload, default=str), capture_output=True, text=True,
    )
    if proc.returncode:
        raise ValueError(proc.stderr)
    return json.loads(proc.stdout)


def snapshot(trial, pack, cases, measured):
    return native("capture", dict(trial=trial, pack=pack, cases=cases, date=measured))


def audit(pack, cases, records, today):
    report = native("audit", dict(pack=pack, cases=cases, records=records, date=today))
    report["findings"] = [tuple(row) for row in report["findings"]]
    return report


def render(report):
    return native("render", report)



class Audit(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        folder = self.root / "skills/amk-guide"
        folder.mkdir(parents=True)
        self.pack = {"amk-guide": (folder, "a")}
        self.cases = [("route", "question", "amk-guide")]
        self.day = date(2026, 12, 29)
        self.body = '---\nname: amk-guide\ndescription: "Check scope"\n---\nUse tools/missing.py'
        (folder / "SKILL.md").write_text(self.body)
        self.trial = {
            "status": "complete",
            "client": "codex",
            "suite": suite_digest(self.cases),
            "skills": {"amk-guide": "a"},
            "private": "do-not-copy",
            "selection": [
                {
                    "id": "route",
                    "expected": "amk-guide",
                    "selected": "none",
                    "passed": True,
                }
            ],
            "probes": [
                {
                    "id": key,
                    "expected": name,
                    "response": True,
                    "marker": True,
                    "activation_match": True,
                }
                for key, _, name, _ in PROBES
            ],
        }

    def test_scoped_results_and_redaction(self):
        record = snapshot(self.trial, self.pack, self.cases, self.day)
        self.assertNotIn("do-not-copy", str(record))
        report = audit(self.pack, self.cases, [record], self.day)
        self.assertEqual(report["clients"]["codex"]["passed"], len(PROBES))
        self.assertIn("copilot", report["unmeasured"])
        self.assertIn(("miss", "amk-guide", "codex / route"), report["findings"])
        self.assertIn("missing.py", render(report))
        (self.root / "tools").mkdir()
        (self.root / "tools/missing.py").touch()
        self.assertNotIn(
            "missing.py", render(audit(self.pack, self.cases, [record], self.day))
        )

    def test_marker_and_activation_are_separate(self):
        for field, kind in [("marker", "marker"), ("activation_match", "activation")]:
            row = self.trial["probes"][0]
            row[field] = False
            record = snapshot(self.trial, self.pack, self.cases, self.day)
            report = audit(self.pack, self.cases, [record], self.day)
            self.assertIn(kind, [k for k, _, _ in report["findings"]])
            row[field] = True
            record["scores"][row["id"]] = True
            with self.assertRaises(ValueError):
                audit(self.pack, self.cases, [record], self.day)

    def test_stale_not_scored(self):
        current = snapshot(self.trial, self.pack, self.cases, self.day)
        for override in [
            {"suite": "old"},
            {"skills": {}},
            {"date": (self.day - timedelta(days=31)).isoformat()},
        ]:
            report = audit(self.pack, self.cases, [current | override], self.day)
            self.assertEqual(report["clients"]["codex"], {"status": "stale"})
            self.assertNotIn("miss", [kind for kind, _, _ in report["findings"]])

    def test_overlap_and_missing_measurement(self):
        folder = self.root / "skills/amk-other"
        folder.mkdir()
        (folder / "SKILL.md").write_text(self.body)
        report = audit(
            self.pack | {"amk-other": (folder, "b")}, self.cases, [], self.day
        )
        self.assertIn(("overlap", "amk-guide", "amk-other (100%)"), report["findings"])
        self.assertFalse(report["clients"])
        self.assertEqual(report["usage"], "unmeasured")

    def test_capture_rejects_mismatches(self):
        for override in [
            {"client": "unexpected"},
            {"status": "incomplete"},
            {"probes": []},
            {"skills": {}},
        ]:
            with self.assertRaises(ValueError):
                snapshot(self.trial | override, self.pack, self.cases, self.day)


if __name__ == "__main__":
    unittest.main()
