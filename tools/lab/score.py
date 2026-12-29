"""Score paired synthetic retrieval runs."""

import argparse
import json
from pathlib import Path
from statistics import median

p = argparse.ArgumentParser()
for name in ["baseline", "candidate", "report"]:
    p.add_argument("--" + name, type=Path, required=True)
a = p.parse_args()
runs = [json.loads((d / "results.json").read_text()) for d in (a.baseline, a.candidate)]


def cases(run):
    return [
        (x["family"], x["world"], x["expected"], x["forbidden"]) for x in run["rows"]
    ]


if (
    cases(runs[0]) != cases(runs[1])
    or not runs[0]["rows"]
    or runs[0]["seed"] != runs[1]["seed"]
):
    p.error("unpaired or empty runs")
lines = [
    "# Scoped passage retrieval",
    "",
    "| Variant | Model | Mode | Cases | Required marker recovered | Foreign marker returned | Median ms |",
    "|---|---|---|---:|---:|---:|---:|",
]
for run in runs:
    rows = run["rows"]
    positive = [x for x in rows if x["expected"]]
    hits = sum(x["expected"] in x["evidence"] for x in positive)
    leaks = sum(x["forbidden"] in x["evidence"] for x in rows)
    lines.append(
        f"| {run['variant']} | {run.get('model', 'bge-small-en-v1.5')} | {run['mode']} | {len(rows)} | {hits}/{len(positive)} | {leaks} | {median(x['ms'] for x in rows):.1f} |"
    )
lines.extend(
    [
        "",
        "The 12 topics have four synthetic worlds each. This measures scope filtering and passage retrieval. Historical changes, abstention by a reader and coding task success require separate evaluations.",
    ]
)
a.report.parent.mkdir(parents=True, exist_ok=True)
a.report.write_text("\n".join(lines) + "\n")
