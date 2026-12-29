"""Opt-in client trials with sanitized output. Never execute the requested workflow."""

import argparse
import hashlib
import json
import os
import re
import subprocess
import tempfile
import time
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
    (
        "variant",
        "En SkyVektor, ¿cómo comprobaría con pruebas de regresión mock si dos secuencias con distinta inspección mantienen los rechazos antes de modificar la skill?",
        "skyvektor-test",
        "amk-learn",
    ),
    ("unrelated", "¿Cuánto suman 17 y 25?", "none", "42"),
]
PATH = re.compile(r"(?:^|/)((?:amk|skyvektor)-[a-z-]+)/SKILL[.]md\b")


def observe(client, events, expected_model=None, routing=None):
    models = set()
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
            if kind == "model.call_start":
                models.add(data.get("model"))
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
    if expected_model and models != {expected_model}:
        raise ValueError("missing or inconsistent Copilot model")
    if routing is not None and client == "copilot":
        routing.append(sorted(models) if models and None not in models else [])
    return loaded, answer


class QuotaExhausted(Exception):
    """Stop a trial before the client retries a provider quota refusal."""


def opencode_output(cmd, work, env, timeout=90):
    # OpenCode retries this error internally without emitting a final JSON event.
    # Inspect only the diagnostic stream. Never echo it or match model output.
    def refused(stderr):
        return any(
            b"level=ERROR" in line
            and b"AI_APICallError: Free usage limit reached" in line
            for line in (stderr or b"").splitlines()
        )

    deadline = time.monotonic() + timeout
    with subprocess.Popen(
        cmd,
        cwd=work,
        env=env,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    ) as process:
        try:
            while True:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise subprocess.TimeoutExpired("opencode", timeout)
                try:
                    output, diagnostics = process.communicate(timeout=min(1, remaining))
                except subprocess.TimeoutExpired as pending:
                    if refused(pending.stderr):
                        raise QuotaExhausted from None
                    continue
                if refused(diagnostics):
                    raise QuotaExhausted
                if process.returncode:
                    raise subprocess.CalledProcessError(process.returncode, "opencode")
                return output.decode()
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()


def invoke(client, prompt, pack, model, select, expected_model=None, routing=None):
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
            cmd = [
                "opencode",
                "run",
                "--print-logs",
                "--pure",
                "--format",
                "json",
                "-m",
                model,
                prompt,
            ]
            output = opencode_output(cmd, work, env)
            return observe(
                client,
                (json.loads(line) for line in output.splitlines() if line.strip()),
            )
        if model and client in {"codex", "copilot"}:
            cmd[2:2] = ["--model", model]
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
            expected_model or (model if client == "copilot" else None),
            routing,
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
    failure = {}

    def call(prompt, select):
        try:
            return runner(prompt, select)
        except QuotaExhausted:
            failure["reason"] = "quota_exhausted"
        except subprocess.TimeoutExpired:
            failure["reason"] = "timeout"
        except (OSError, subprocess.SubprocessError):
            failure["reason"] = "client_error"
        except (ValueError, TypeError, KeyError):
            failure["reason"] = "invalid_response"
        return set(), ""

    loaded, answer = call(prompt, True)
    if not answer:
        return {"client": client, "status": "unavailable", **failure}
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
        **failure,
        "selection": scores,
        "probes": rows,
    }


def suite_digest(cases):
    return hashlib.sha256(json.dumps([cases, PROBES]).encode()).hexdigest()


def outcomes(report):
    if report["status"] != "complete":
        raise ValueError("incomplete trial")
    results = {}
    for section in ("selection", "probes"):
        if not report[section]:
            raise ValueError("empty trial")
        for row in report[section]:
            key = (section, row["id"], row["expected"])
            if key in results:
                raise ValueError("duplicate trial case")
            if section == "selection":
                results[key] = row["selected"] == row["expected"]
            else:
                if row["response"] is not True:
                    raise ValueError("missing probe response")
                results[key] = row["activation_match"] is True and row["marker"] is True
    return results


def compare(before, after):
    """Compare paired outcomes. Any loss vetoes aggregate gains."""

    if before.get("routing") != after.get("routing"):
        raise ValueError("different per-case model routing")
    if any(before[k] != after[k] for k in ("client", "model", "suite")):
        raise ValueError("different client, model or evaluation suite")
    left, right = outcomes(before), outcomes(after)
    if left.keys() != right.keys() or before["skills"].keys() != after["skills"].keys():
        raise ValueError("different cases or skill catalogs")
    changes = sorted(
        k for k in before["skills"] if before["skills"][k] != after["skills"][k]
    )
    gains = sorted(k[1] for k in left if right[k] and not left[k])
    losses = sorted(k[1] for k in left if left[k] and not right[k])
    return {
        "changed": changes,
        "before": sum(left.values()),
        "after": sum(right.values()),
        "total": len(left),
        "gains": gains,
        "regressions": losses,
        "verdict": "regression" if losses else "improved" if gains else "unchanged",
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--live", choices=["codex", "copilot", "opencode"], required=True
    )
    models = parser.add_mutually_exclusive_group()
    models.add_argument("--model")
    models.add_argument(
        "--expect-model",
        help="Require this observed Copilot model on every call without forcing provider routing",
    )
    parser.add_argument(
        "--baseline", type=Path, help="Compare with an earlier complete trial JSON"
    )
    parser.add_argument("--skyvektor", type=Path, required=True)
    args = parser.parse_args()
    if args.expect_model and args.live != "copilot":
        parser.error("--expect-model requires Copilot")
    if args.live == "opencode" and not args.model:
        parser.error("Choose an OpenCode model available without credentials")
    pack, cases = load_cases(ROOT, "amk")
    extra, more = load_cases(args.skyvektor.resolve(), "skyvektor")
    pack.update(extra)
    sync(pack, [destinations()[args.live]], "check")
    routing = []
    report = run(
        args.live,
        pack,
        cases + more,
        lambda p, s: invoke(
            args.live, p, pack, args.model, s, args.expect_model, routing
        ),
    )
    report.update(
        model=args.model or args.expect_model or "client-default",
        suite=suite_digest(cases + more),
        skills={name: data[1] for name, data in pack.items()},
    )
    if args.live == "copilot":
        report["routing"] = hashlib.sha256(json.dumps(routing).encode()).hexdigest()
        if report["status"] == "complete" and (
            len(routing) != 1 + len(PROBES) or not all(routing)
        ):
            report["status"] = "incomplete"
    if args.baseline:
        try:
            report["comparison"] = compare(
                json.loads(args.baseline.read_text()), report
            )
        except (OSError, KeyError, TypeError, AttributeError, ValueError):
            report["comparison"] = {"verdict": "incomparable"}
    print(json.dumps(report))
    if (
        report["status"] != "complete"
        or report.get("comparison", {}).get("verdict") in ("regression", "incomparable")
        or not all(r["passed"] for r in report["selection"])
        or not all(r["activation_match"] and r["marker"] for r in report["probes"])
    ):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
