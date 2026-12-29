import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from evaluate_skills import ROOT, evaluate, load_cases, parse_events


def response(text):
    return (
        json.dumps(
            {"type": "item.completed", "item": {"type": "agent_message", "text": text}}
        )
        + "\n"
        + json.dumps({"type": "turn.completed"})
    )


class Routes(unittest.TestCase):
    def test_blind_and_negative(self):
        pack, cases = load_cases(ROOT, "amk")
        self.assertEqual(len(cases), 10)
        rows = evaluate(cases, pack, lambda prompt: "none")
        self.assertEqual(sum(r["passed"] for r in rows), 1)
        self.assertEqual(parse_events(response("amk-history")), "amk-history")
        self.assertEqual(parse_events(response("none").splitlines()[0]), "invalid")

    def test_tool_attempt_and_redaction(self):
        raw = (
            json.dumps({"type": "item.started", "item": {"type": "command_execution"}})
            + "\n"
            + response("none")
        )
        self.assertEqual(parse_events(raw), "tool_attempt")
        pack, cases = load_cases(ROOT, "amk")
        rows = evaluate(cases, pack, lambda _: "private-marker")
        self.assertNotIn("private-marker", json.dumps(rows))
        self.assertFalse(any(row["passed"] for row in rows))
        self.assertEqual(len(evaluate(cases, pack, lambda _: "tool_attempt")), 1)


if __name__ == "__main__":
    unittest.main()
