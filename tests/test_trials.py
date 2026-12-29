import copy
import json
import subprocess
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from skill_trials import (
    QuotaExhausted,
    compare,
    invoke,
    observe,
    opencode_output,
    outcomes,
    run,
)


class Trial(unittest.TestCase):
    def test_copilot_model_and_prompt_arguments(self):
        event = {"type": "model.call_start", "data": {"model": "chosen"}}
        with patch("skill_trials.subprocess.run") as runner:
            runner.return_value.stdout = json.dumps(event)
            invoke("copilot", "synthetic", {}, "chosen", True)
            args = runner.call_args.args[0]
            self.assertEqual(args[args.index("--model") + 1], "chosen")
            self.assertEqual(args[-2:], ["-p", "synthetic"])
            invoke("copilot", "synthetic", {}, None, True, "chosen")
            self.assertNotIn("--model", runner.call_args.args[0])
        routing = []
        observe("copilot", [event, event], routing=routing)
        self.assertEqual(routing, [["chosen"]])
        for events in [
            [],
            [event, {"type": "model.call_start", "data": {"model": "other"}}],
        ]:
            with self.assertRaises(ValueError):
                observe("copilot", events, "chosen")

    def test_paired_trial_veto(self):
        before = {
            "client": "codex",
            "model": "test",
            "suite": "v1",
            "skills": {"amk-guide": "old"},
            "status": "complete",
            "selection": [{"id": "route", "expected": "amk-guide", "selected": "none"}],
            "probes": [
                {
                    "id": "negative",
                    "expected": "none",
                    "response": True,
                    "marker": True,
                    "activation_match": True,
                }
            ],
        }
        after = copy.deepcopy(before)
        after["skills"]["amk-guide"] = "new"
        self.assertEqual(compare(before, after)["verdict"], "unchanged")
        after["selection"][0]["selected"] = "amk-guide"
        self.assertEqual(compare(before, after)["gains"], ["route"])
        self.assertEqual(compare(before, after)["verdict"], "improved")
        after["probes"][0]["activation_match"] = False
        self.assertEqual(compare(before, after)["verdict"], "regression")
        for change in [
            {"client": "other"},
            {"routing": "changed"},
            {"suite": "v2"},
            {"status": "incomplete"},
            {"probes": []},
            {"selection": after["selection"] * 2},
        ]:
            with self.assertRaises(ValueError):
                compare(before, after | change)

    def test_codex_requires_successful_read(self):
        item = {
            "type": "command_execution",
            "command": "cat /skills/amk-history/SKILL.md",
            "exit_code": 0,
            "aggregated_output": "---\nname: amk-history\n---",
        }
        events = [{"type": "item.completed", "item": item}]
        self.assertEqual(observe("codex", events)[0], {"amk-history"})
        item["exit_code"] = 1
        self.assertFalse(observe("codex", events)[0])
        item["exit_code"] = 0
        item["aggregated_output"] = ""
        self.assertFalse(observe("codex", events)[0])

    def test_copilot_requires_matching_completion(self):
        events = [
            {
                "type": "tool.execution_start",
                "data": {
                    "toolName": "skill",
                    "toolCallId": "a",
                    "arguments": {"skill": "amk-guide"},
                },
            },
            {
                "type": "tool.execution_complete",
                "data": {"toolCallId": "b", "success": True},
            },
        ]
        self.assertFalse(observe("copilot", events)[0])
        events[1]["data"]["toolCallId"] = "a"
        self.assertEqual(observe("copilot", events)[0], {"amk-guide"})

    def test_quota_interrupts_retries_without_leaking_diagnostics(self):
        message = "level=ERROR error=AI_APICallError: Free usage limit reached. private-marker"
        script = f"import sys,time; print({message!r},file=sys.stderr,flush=True); time.sleep(8)"

        def trial(prompt, select):
            return opencode_output(
                [sys.executable, "-c", script], None, None, timeout=3
            )

        result = run("opencode", {}, [], trial)
        self.assertEqual(
            result,
            {
                "client": "opencode",
                "status": "unavailable",
                "reason": "quota_exhausted",
            },
        )
        # The same bytes in model output are ordinary text.
        self.assertEqual(
            opencode_output(
                [sys.executable, "-c", f"print({message!r})"], None, None
            ).strip(),
            message,
        )

    def test_partial_quota_and_timeout_do_not_score(self):
        def partial(prompt, select):
            if select:
                return set(), '["none"]'
            raise QuotaExhausted

        cases = [("a", "question", "none")]
        result = run("opencode", {}, cases, partial)
        self.assertEqual(result["status"], "incomplete")
        self.assertEqual(result["reason"], "quota_exhausted")
        with self.assertRaises(ValueError):
            outcomes(result)

        def timed_out(prompt, select):
            raise subprocess.TimeoutExpired("private-marker", 90)

        result = run("opencode", {}, cases, timed_out)
        self.assertEqual(result["reason"], "timeout")
        self.assertNotIn("private-marker", json.dumps(result))

    def test_opencode_ignores_failed_tools(self):
        state = {"status": "error", "input": {"name": "skyvektor-guide"}}
        events = [{"type": "tool_use", "part": {"tool": "skill", "state": state}}]
        self.assertFalse(observe("opencode", events)[0])
        state["status"] = "completed"
        self.assertEqual(observe("opencode", events)[0], {"skyvektor-guide"})

    def test_no_credit_for_missing_response_or_echo(self):
        cases = [("q", "Question", "amk-history")]
        report = run(
            "codex",
            {"amk-history"},
            cases,
            lambda p, s: (set(), '["private-marker"]' if s else ""),
        )
        self.assertEqual(report["status"], "incomplete")
        self.assertFalse(report["selection"][0]["passed"])
        self.assertNotIn("private-marker", json.dumps(report))
        report = run("opencode", {}, cases, lambda p, s: (set(), ""))
        self.assertEqual(report["status"], "unavailable")


if __name__ == "__main__":
    unittest.main()
