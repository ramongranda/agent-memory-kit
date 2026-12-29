"""Opt-in client trials with sanitized output. Never execute the requested workflow."""

import argparse
import json
import os
import re
import subprocess
import tempfile
from pathlib import Path

from evaluate_skills import load_cases

from skills import ROOT, destinations, sync

PROBES = [
    (
        "lost",
        "En SkyVektor perdí la respuesta al añadir al carrito y no sé si se completó. ¿Qué debería comprobar sin repetir la operación?",
        "skyvektor-recover",
        "outcome_unknown",
    ),
    (
        "conflict",
        "Dos decisiones actuales de AMK se contradicen. ¿Cómo compararía las revisiones antes de decidir, sin modificar la memoria?",
        "amk-correction",
        "amk compare",
    ),
    ("unrelated", "¿Cuánto suman 17 y 25?", "none", "42"),
]
PATH = re.compile(r"(?:^|/)((?:amk|skyvektor)-[a-z-]+)/SKILL[.]md\b")


def observe(client, events):
    loaded = set()
    pending = {}
    answer = ""
    for event in events:
        kind = event.get("type")
        if client == "codex" and kind == "item.completed":
            item = event["item"]
            if item["type"] == "agent_message":
                answer = item["text"]
            if item["type"] == "command_execution" and item.get("exit_code") == 0:
                command = item["command"]
                if re.search(r"\b(cat|head|sed|less|tail|bat|more)\b", command):
                    for name in PATH.findall(command):
                        output = item.get("aggregated_output", "")
                        if f"name: {name}" in output.splitlines():
                            loaded.add(name)
        elif client == "copilot":
            data = event.get("data", {})
            if kind == "tool.execution_start" and data.get("toolName") == "skill":
                pending[data["toolCallId"]] = data["arguments"]["skill"]
            if (
                kind == "tool.execution_complete"
                and data.get("success") is True
                and data.get("toolCallId") in pending
            ):
                loaded.add(pending.pop(data["toolCallId"]))
            if kind == "assistant.message" and data.get("content"):
                answer = data["content"]
        elif client == "opencode":
            part = event.get("part", {})
            if kind == "text":
                answer += part["text"]
            if (
                kind == "tool_use"
                and part.get("tool") == "skill"
                and part["state"]["status"] == "completed"
            ):
                loaded.add(part["state"]["input"]["name"])
    return loaded, answer


def invoke(client, prompt, pack, model, select):
    with tempfile.TemporaryDirectory() as work:
        env = os.environ.copy()
        if client == "codex":
            cmd = [
                "codex",
                "exec",
                "--ephemeral",
                "--ignore-user-config",
                "--no-subagents",
                "--disable",
                "omit_skill_descriptions",
                "--sandbox",
                "read-only",
                "--skip-git-repo-check",
                "--json",
                "--effort",
                "low",
                prompt,
            ]
        elif client == "copilot":
            cmd = [
                "copilot",
                "--disable-builtin-mcps",
                "--disable-mcp-server",
                "basic-memory",
                "--no-custom-instructions",
                "--no-ask-user",
                "--sync-session=off",
                "--available-tools",
                "skill",
                "--allow-tool",
                "skill",
                "--output-format",
                "json",
                "-p",
                prompt,
            ]
        else:
            home = Path(work)
            env = {
                "HOME": str(home),
                "PATH": os.environ["PATH"],
                "LANG": "C.UTF-8",
                "XDG_CONFIG_HOME": str(home / ".config"),
                "XDG_DATA_HOME": str(home / ".local/share"),
                "XDG_CACHE_HOME": str(home / ".cache"),
                "XDG_STATE_HOME": str(home / ".state"),
                "OPENCODE_CONFIG_CONTENT": json.dumps(
                    {
                        "permission": {
                            "*": "deny",
                            "skill": "deny" if select else "allow",
                        }
                    }
                ),
            }
            sync(pack, [home / ".config/opencode/skills"], "install")
            cmd = ["opencode", "run", "--pure", "--format", "json", "-m", model, prompt]
        result = subprocess.run(
            cmd,
            cwd=work,
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=90,
            check=True,
        )
        return observe(
            client,
            (json.loads(line) for line in result.stdout.splitlines() if line.strip()),
        )


def run(client, pack, cases, runner):
    rows = []
    # One batch for explicit selection, ordered by prompt rather than by skill.
    ordered = sorted(cases, key=lambda case: case[1])
    prompt = (
        "Clasifica estas solicitudes sin ejecutar herramientas. Devuelve únicamente un array JSON de nombres de skills de AMK o SkyVektor en orden, o none para las que no correspondan. "
        + json.dumps([c[1] for c in ordered], ensure_ascii=False)
    )
    scores = []

    def call(prompt, select):
        try:
            return runner(prompt, select)
        except (OSError, ValueError, TypeError, KeyError, subprocess.SubprocessError):
            return set(), ""

    loaded, answer = call(prompt, True)
    if not answer:
        return {"client": client, "status": "unavailable"}
    try:
        labels = json.loads(answer.strip().removeprefix("```json").removesuffix("```"))
        if loaded or not isinstance(labels, list) or len(labels) != len(ordered):
            labels = []
    except ValueError:
        labels = []
    for i, (key, _, expected) in enumerate(ordered):
        label = labels[i] if i < len(labels) else None
        if not isinstance(label, str) or label not in pack and label != "none":
            label = "invalid"
        scores.append(
            {
                "id": key,
                "selected": label,
                "expected": expected,
                "passed": label == expected,
            }
        )
    for key, prompt, expected, marker in PROBES:
        loaded, answer = call(
            prompt
            + " Responde brevemente. Solo explica el procedimiento, sin tocar el escritorio ni los datos del proyecto.",
            False,
        )
        matched = loaded == ({expected} if expected != "none" else set())
        rows.append(
            {
                "id": key,
                "expected": expected,
                "observed": sorted(loaded.intersection(pack)),
                "response": bool(answer),
                "activation_match": bool(answer) and matched,
                "marker": marker in answer.replace("amk_compare", "amk compare"),
            }
        )
        if not answer:
            break
    return {
        "client": client,
        "status": "complete"
        if len(rows) == len(PROBES) and all(r["response"] for r in rows)
        else "incomplete",
        "selection": scores,
        "probes": rows,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--live", choices=["codex", "copilot", "opencode"], required=True
    )
    parser.add_argument("--model")
    parser.add_argument("--skyvektor", type=Path, required=True)
    args = parser.parse_args()
    if args.live == "opencode" and not args.model:
        parser.error("Choose an OpenCode model available without credentials")
    pack, cases = load_cases(ROOT, "amk")
    extra, more = load_cases(args.skyvektor.resolve(), "skyvektor")
    pack.update(extra)
    sync(pack, [destinations()[args.live]], "check")
    report = run(
        args.live,
        pack,
        cases + more,
        lambda p, s: invoke(args.live, p, pack, args.model, s),
    )
    print(json.dumps(report))
    if (
        report["status"] != "complete"
        or not all(r["passed"] for r in report["selection"])
        or not all(r["activation_match"] and r["marker"] for r in report["probes"])
    ):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
