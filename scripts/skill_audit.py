"""Audit reviewed skill packs without client credentials or memory access."""

import argparse
import json
import re
from datetime import UTC, date, datetime
from itertools import combinations
from pathlib import Path

from evaluate_skills import load_cases
from skill_trials import PROBES, outcomes, suite_digest

from skills import ROOT

CLIENTS = {"codex", "copilot", "opencode"}
REF = re.compile(r"(?<![\w/.-])(?:tools|scripts|examples|docs|eval)/[a-zA-Z0-9_./-]+")
ACTIONS = {
    "missing": "Correct the path or remove the obsolete instruction. Verify the replacement in a clean checkout.",
    "overlap": "Separate the two triggers. Preserve unique refusal paths and test both routes before considering consolidation.",
    "marker": "Keep the current trigger. Make the required response explicit and retest the handoff on a fresh profile.",
    "activation": "Review the activation trigger against competing skills and retest the same prompt.",
    "miss": "Review the failing case. Clarify the trigger or missing response guidance and rerun the paired trial.",
    "refresh": "Run a fresh synthetic trial with the current catalog and replace the reviewed evidence.",
}


def catalog_pair(sky):
    pack, cases = load_cases(ROOT, "amk")
    extra, more = load_cases(sky, "skyvektor")
    return pack | extra, cases + more


def case_map(cases):
    return {key: name for key, _, name in cases} | {
        key: name for key, _, name, _ in PROBES
    }


def snapshot(trial, pack, cases, measured):
    scores = outcomes(trial)
    expected = {("selection", k, name) for k, _, name in cases}
    expected.update(("probes", k, name) for k, _, name, _ in PROBES)
    if (
        trial["client"] not in CLIENTS
        or set(scores) != expected
        or trial["suite"] != suite_digest(cases)
        or trial["skills"] != {name: data[1] for name, data in pack.items()}
    ):
        raise ValueError("trial does not match the reviewed catalog")
    return {
        "client": trial["client"],
        "date": measured.isoformat(),
        "suite": trial["suite"],
        "skills": trial["skills"],
        "scores": {k: ok for (_, k, _), ok in scores.items()},
        "probes": {
            row["id"]: [row["activation_match"] is True, row["marker"] is True]
            for row in trial["probes"]
        },
    }


def audit(pack, cases, evidence, today):
    findings = []
    profiles = {}
    stats = {}
    for name, (folder, _) in sorted(pack.items()):
        text = (folder / "SKILL.md").read_text()
        desc = json.loads(text.splitlines()[2][13:])
        profiles[name] = [
            set(re.findall("[a-z0-9]+", part.lower()))
            for part in (desc, text.split("---", 2)[2])
        ]
        root = folder.parents[1]
        for ref in sorted(set(REF.findall(text))):
            path = root / ref.rstrip(".")
            if path.resolve() != path or not path.is_file():
                findings.append(("missing", name, ref))
    for a, b in combinations(profiles, 2):
        score = max(
            len(x & y) / len(x | y) if x and y else 0
            for x, y in zip(profiles[a], profiles[b], strict=True)
        )
        if score >= 0.8:
            findings.append(("overlap", a, f"{b} ({score:.0%})"))
    mapping = case_map(cases)
    hashes = {name: value[1] for name, value in pack.items()}
    for record in evidence:
        client = record["client"]
        if client not in CLIENTS or client in stats:
            raise ValueError("unknown or duplicate client")
        age = (today - date.fromisoformat(record["date"])).days
        scores = record["scores"]
        probes = record["probes"]
        if any(
            not isinstance(flags, list)
            or len(flags) != 2
            or any(type(v) is not bool for v in flags)
            or all(flags) != scores.get(key)
            for key, flags in probes.items()
        ):
            raise ValueError("invalid probe evidence")
        if age < 0 or any(type(v) is not bool for v in scores.values()):
            raise ValueError("invalid trial evidence")
        if (
            age > 30
            or record["skills"] != hashes
            or record["suite"] != suite_digest(cases)
            or set(scores) != set(mapping)
            or set(probes) != {k for k, *_ in PROBES}
        ):
            stats[client] = {"status": "stale"}
            findings.append(
                ("refresh", client, "older than 30 days or catalog mismatch")
            )
            continue
        stats[client] = {
            "status": "measured",
            "passed": sum(scores.values()),
            "total": len(scores),
        }
        for key, ok in scores.items():
            if not ok:
                detail = f"{client} / {key}"
                if key not in probes:
                    findings.append(("miss", mapping[key], detail))
                elif not probes[key][0]:
                    findings.append(("activation", mapping[key], detail))
                else:
                    marker = next(m for k, _, _, m in PROBES if k == key)
                    findings.append(
                        ("marker", mapping[key], f"{detail} / expected {marker}")
                    )
    if not stats:
        findings.append(("refresh", "catalog", "no reviewed trial"))
    return {
        "skills": len(pack),
        "clients": stats,
        "unmeasured": sorted(CLIENTS - stats.keys()),
        "findings": sorted(findings),
        "usage": "unmeasured",
    }


def render(report):
    rows = [
        "# Skill review",
        "",
        f"Reviewed {report['skills']} skills. Field usage is unmeasured.",
        "",
    ]
    for client, data in sorted(report["clients"].items()):
        result = (
            "stale"
            if data["status"] == "stale"
            else f"{data['passed']}/{data['total']} synthetic cases"
        )
        rows.append(f"- {client} — {result}")
    for client in report["unmeasured"]:
        rows.append(f"- {client} — unmeasured")
    rows += ["", "## Proposed changes", ""]
    for kind, name, detail in report["findings"]:
        rows.append(f"- [ ] `{name}` · {kind} · `{detail}` — {ACTIONS[kind]}")
    if not report["findings"]:
        rows.append("No changes suggested by the current checks.")
    rows += [
        "",
        "Review the evidence before editing any skill. Reject any regression in the paired trial.",
        "See [the evaluation guide](skills.md).",
        "",
    ]
    return "\n".join(rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--skyvektor", required=True, type=Path)
    parser.add_argument("--output", type=Path, default=ROOT / "target/skill-audit")
    parser.add_argument(
        "--capture", type=Path, help="Export one local trial for review"
    )
    parser.add_argument("--measured", type=date.fromisoformat)
    args = parser.parse_args()
    pack, cases = catalog_pair(args.skyvektor.resolve())
    today = datetime.now(UTC).date()
    args.output.mkdir(parents=True, exist_ok=True)
    if args.capture:
        if not args.measured or args.measured > today:
            parser.error(
                "provide the original measurement date with --measured YYYY-MM-DD"
            )
        sample = snapshot(
            json.loads(args.capture.read_text()), pack, cases, args.measured
        )
        path = args.output / (sample["client"] + ".json")
        path.write_text(json.dumps(sample, sort_keys=True, indent=2) + "\n")
        print(path)
        return
    records = [
        json.loads(p.read_text())
        for p in sorted((ROOT / "eval/skill-evidence").glob("*.json"))
    ]
    report = audit(pack, cases, records, today)
    body = render(report)
    (args.output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    (args.output / "review.md").write_text(body)
    print(body)


if __name__ == "__main__":
    main()
