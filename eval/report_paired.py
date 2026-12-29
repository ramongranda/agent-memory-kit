#!/usr/bin/env python3
"""Summarize paired latency measurements from a JSON input file."""

import argparse
import json
import math
import random
import sys


BOOTSTRAP_REPLICATES = 2000
BOOTSTRAP_SEED = 20270105
QUANTILE = 0.95


def inclusive_quantile(values, probability):
    """Return a linearly interpolated inclusive quantile."""
    ordered = sorted(values)
    if not ordered:
        raise ValueError("cannot calculate a quantile from no observations")
    position = (len(ordered) - 1) * probability
    lower = math.floor(position)
    upper = math.ceil(position)
    if lower == upper:
        return ordered[lower]
    fraction = position - lower
    return ordered[lower] + fraction * (ordered[upper] - ordered[lower])


def validate_rows(data):
    if not isinstance(data, dict):
        raise ValueError("input JSON must be an object")
    rows = data.get("paired_latency_ms")
    if not isinstance(rows, list):
        raise ValueError("'paired_latency_ms' must be a list")
    if not rows:
        raise ValueError("'paired_latency_ms' must not be empty")

    for index, row in enumerate(rows):
        label = f"paired_latency_ms[{index}]"
        if not isinstance(row, dict):
            raise ValueError(f"{label} must be an object")

        family = row.get("family")
        if isinstance(family, bool) or not isinstance(family, int):
            raise ValueError(f"{label}.family must be an integer")

        answerable = row.get("answerable")
        if not isinstance(answerable, bool):
            raise ValueError(f"{label}.answerable must be a boolean")

        first = row.get("first")
        if first not in ("baseline", "current"):
            raise ValueError(f"{label}.first must be 'baseline' or 'current'")

        for arm in ("baseline", "current"):
            values = row.get(arm)
            if not isinstance(values, dict):
                raise ValueError(f"{label}.{arm} must be an object")
            for metric in ("total", "search", "read"):
                value = values.get(metric)
                if (
                    isinstance(value, bool)
                    or not isinstance(value, (int, float))
                    or not math.isfinite(value)
                    or value < 0
                ):
                    raise ValueError(
                        f"{label}.{arm}.{metric} must be a finite, "
                        "non-negative number of milliseconds"
                    )

    return rows


def percentile_difference(rows):
    baseline = [row["baseline"]["total"] for row in rows]
    current = [row["current"]["total"] for row in rows]
    return inclusive_quantile(current, QUANTILE) - inclusive_quantile(
        baseline, QUANTILE
    )


def bootstrap_interval(answerable_rows):
    families = {}
    for row in answerable_rows:
        families.setdefault(row["family"], []).append(row)

    family_ids = list(families)
    rng = random.Random(BOOTSTRAP_SEED)
    estimates = []

    for _ in range(BOOTSTRAP_REPLICATES):
        sampled_rows = []
        for family_id in rng.choices(family_ids, k=len(family_ids)):
            sampled_rows.extend(families[family_id])
        estimates.append(percentile_difference(sampled_rows))

    return [
        inclusive_quantile(estimates, 0.025),
        inclusive_quantile(estimates, 0.975),
    ]


def answerable_analysis(rows):
    answerable_rows = [row for row in rows if row["answerable"]]
    if not answerable_rows:
        raise ValueError("at least one answerable row is required for analysis")

    paired_differences = [
        row["current"]["total"] - row["baseline"]["total"] for row in answerable_rows
    ]

    by_first = {
        first: arm_summary([row for row in answerable_rows if row["first"] == first])
        for first in ("baseline", "current")
    }
    return {
        "count": len(answerable_rows),
        "p95_difference_ms": percentile_difference(answerable_rows),
        "bootstrap_95_percentile_interval_ms": bootstrap_interval(answerable_rows),
        "median_paired_difference_ms": inclusive_quantile(paired_differences, 0.5),
        "p95_by_first": by_first,
        "bootstrap": {
            "replicates": BOOTSTRAP_REPLICATES,
            "seed": BOOTSTRAP_SEED,
            "sampling_unit": "family",
        },
    }


def arm_summary(rows):
    if not rows:
        return {"count": 0}
    p95 = {
        arm: inclusive_quantile([row[arm]["total"] for row in rows], QUANTILE)
        for arm in ("baseline", "current")
    }
    return {
        "count": len(rows),
        "p95_ms": p95,
        "p95_difference_ms": p95["current"] - p95["baseline"],
    }


def summarize(rows):
    return {
        "all": arm_summary(rows),
        "answerable": arm_summary([row for row in rows if row["answerable"]]),
        "empty": arm_summary([row for row in rows if not row["answerable"]]),
        "answerable_analysis": answerable_analysis(rows),
    }


def main():
    parser = argparse.ArgumentParser(
        description="Analyze paired latency measurements in milliseconds."
    )
    parser.add_argument("input_json", help="path to the input JSON file")
    args = parser.parse_args()

    try:
        with open(args.input_json, "r", encoding="utf-8") as input_file:
            data = json.load(input_file)
        rows = validate_rows(data)
        summary = summarize(rows)
    except (OSError, json.JSONDecodeError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2

    print(json.dumps(summary, indent=2, allow_nan=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
