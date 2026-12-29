"""Replay paired evidence through a fixed reader and independently verify its edits."""

import argparse
import json
import random
import re
import statistics
import tempfile
from pathlib import Path


def reader(task, evidence, checkout):
    headings = re.split(r"(?m)^# ([^\n]+)\n", evidence)
    for title, body in zip(headings[1::2], headings[2::2]):
        if title != task:
            continue
        value = re.search(r"\bfixture-[0-9a-f]{12}\b", body)
        if value:
            (checkout / "settings.json").write_text(json.dumps({task: value[0]}))
            return


def verify(row, evidence):
    with tempfile.TemporaryDirectory() as tmp:
        checkout = Path(tmp)
        reader(row["family"], evidence, checkout)
        file = checkout / "settings.json"
        if row["expected"] is None:
            return not file.exists()
        return file.exists() and json.loads(file.read_text()) == {
            row["family"]: row["expected"]
        }


def interval(values):
    rng = random.Random(9071)
    draws = sorted(
        statistics.mean(rng.choices(values, k=len(values))) for _ in range(5000)
    )
    return f"{100 * draws[124]:.1f} to {100 * draws[4874]:.1f}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()
    baseline, candidate = [
        json.loads((path / "results.json").read_text())
        for path in (args.baseline, args.candidate)
    ]
    rows = candidate["rows"]
    keys = ("family", "world", "expected", "forbidden")
    identity = lambda run: [tuple(row[k] for k in keys) for row in run["rows"]]
    if (
        not rows
        or baseline["seed"] != candidate["seed"]
        or identity(baseline) != identity(candidate)
    ):
        parser.error("paired recorded queries required")
    scores = {}
    report = [
        "# Verified synthetic configuration edits",
        "",
        "One deterministic reader writes a JSON setting using the first matching topic and value in its evidence. A separate verifier checks the file or the required abstention. Each case uses a fresh directory.",
        "",
        "| Evidence | Correct edits | Correct abstentions | Complete families |",
        "|---|---:|---:|---:|",
    ]
    for variant, packets in [
        ("No memory", [""] * len(rows)),
        ("B", [r["evidence"] for r in baseline["rows"]]),
        ("C", [r["evidence"] for r in rows]),
        (
            "C with relevant passage withheld",
            [
                re.sub(
                    r"(?m)^.*" + re.escape(r["expected"]) + r".*$", "", r["evidence"]
                )
                if r["expected"]
                else r["evidence"]
                for r in rows
            ],
        ),
        (
            "Oracle",
            [
                f"# {r['family']}\n{r['expected']}" if r["expected"] else ""
                for r in rows
            ],
        ),
    ]:
        outcomes = [verify(r, evidence) for r, evidence in zip(rows, packets)]
        groups = {}
        for r, passed in zip(rows, outcomes):
            groups.setdefault(r["family"], []).append(passed)
        scores[variant] = {k: statistics.mean(v) for k, v in groups.items()}
        counts = []
        for positive in (True, False):
            subset = [
                ok for r, ok in zip(rows, outcomes) if bool(r["expected"]) == positive
            ]
            counts.append(f"{sum(subset)}/{len(subset)}")
        report.append(
            f"| {variant} | {' | '.join(counts)} | {sum(all(v) for v in groups.values())}/{len(groups)} |"
        )
    report.append("")
    for a, b in [("C", "B"), ("C", "C with relevant passage withheld")]:
        values = [value - scores[b][k] for k, value in scores[a].items()]
        report.append(
            f"{a} versus {b}: {100 * statistics.mean(values):+.1f} percentage points, paired 95% family bootstrap interval {interval(values)} points.\n"
        )
    report.append(
        "This fixed-format exercise measures the effect of retrieved evidence on the resulting file. Hosted model performance and transfer to unrelated coding tasks remain unmeasured."
    )
    args.report.write_text("\n".join(report) + "\n")


if __name__ == "__main__":
    main()
