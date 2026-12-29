"""Evaluate skill selection with synthetic prompts. Explicit opt-in for hosted inference."""

import argparse
import hashlib
import json
import subprocess
import tempfile
from pathlib import Path

from skills import ROOT, catalog, destinations, sync

INSTRUCTION = (
    "Clasificación sintética. Devuelve solo el nombre de la skill instalada más específica "
    "de Agent Memory Kit o SkyVektor para esta petición, o none si ninguna corresponde. "
    "No uses herramientas ni ejecutes la petición. Petición: "
)


def load_cases(root, prefix):
    pack = catalog(root, prefix)
    rows = json.loads((root / "eval/skill-routes.json").read_text(encoding="utf-8"))
    if set(rows) != set(pack) | {"none"} or len(set(rows.values())) != len(rows):
        raise ValueError("Incomplete or duplicated routing cases")
    for prompt in rows.values():
        if (
            not prompt.strip()
            or len(prompt) > 512
            or any(name in prompt.lower() for name in pack)
        ):
            raise ValueError("Empty, oversized or explicitly named skill prompt")
    return pack, [
        (prefix + "-" + str(i), prompt, name)
        for i, (name, prompt) in enumerate(rows.items(), 1)
    ]


def parse_events(raw):
    messages = []
    completed = False
    for line in raw.splitlines():
        event = json.loads(line)
        if event["type"] in ("turn.failed", "error"):
            return "failed"
        if event["type"] == "turn.completed":
            completed = True
        if event["type"].startswith("item."):
            item = event["item"]
            if item["type"] not in ("reasoning", "agent_message"):
                return "tool_attempt"
            if event["type"] == "item.completed" and item["type"] == "agent_message":
                messages.append(item["text"].strip())
    return messages[0] if completed and len(messages) == 1 else "invalid"


def classify(prompt, descriptions=False):
    with tempfile.TemporaryDirectory() as work:
        result = subprocess.run(
            [
                "codex",
                "exec",
                "--ephemeral",
                "--ignore-user-config",
                "--no-subagents",
                *(["--disable", "omit_skill_descriptions"] if descriptions else []),
                "--disable",
                "shell_tool",
                "--disable",
                "unified_exec",
                "--sandbox",
                "read-only",
                "--skip-git-repo-check",
                "--json",
                "-c",
                'model_reasoning_effort="low"',
                INSTRUCTION + prompt,
            ],
            cwd=work,
            capture_output=True,
            text=True,
            timeout=60,
            check=True,
        )
        return parse_events(result.stdout)


def evaluate(cases, pack, runner):
    rows = []
    for key, prompt, expected in cases:
        try:
            choice = runner(prompt)
        except (OSError, ValueError, TypeError, KeyError, subprocess.SubprocessError):
            choice = "failed"
        if choice not in pack and choice not in {
            "none",
            "failed",
            "tool_attempt",
            "invalid",
        }:
            choice = "invalid"
        rows.append(
            {
                "id": key,
                "expected": expected,
                "selected": choice,
                "passed": choice == expected,
            }
        )
        if choice in {"tool_attempt", "failed"}:
            break
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--skyvektor", type=Path)
    parser.add_argument(
        "--live-codex",
        action="store_true",
        help="Send one synthetic prompt per case using current Codex login",
    )
    parser.add_argument(
        "--with-descriptions",
        action="store_true",
        help="Disable Codex description omission only in test sessions",
    )
    args = parser.parse_args()
    pack, cases = load_cases(ROOT, "amk")
    if args.skyvektor:
        extra, more = load_cases(args.skyvektor.resolve(), "skyvektor")
        pack.update(extra)
        cases.extend(more)
    fingerprint = hashlib.sha256(
        json.dumps(
            [cases, INSTRUCTION, sorted((k, v[1]) for k, v in pack.items())]
        ).encode()
    ).hexdigest()
    if not args.live_codex:
        print(
            json.dumps({"mode": "validate", "cases": len(cases), "digest": fingerprint})
        )
        return
    sync(pack, [destinations()["codex"]], "check")
    rows = evaluate(cases, pack, lambda p: classify(p, args.with_descriptions))
    passed = sum(row["passed"] for row in rows)
    print(
        json.dumps(
            {
                "mode": "codex_selection",
                "with_descriptions": args.with_descriptions,
                "digest": fingerprint,
                "planned": len(cases),
                "passed": passed,
                "rows": rows,
            }
        )
    )
    if passed != len(cases):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
