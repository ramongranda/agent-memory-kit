"""Mine ordered observations within one binding. No persistent secondary index."""

import hashlib
import json
import re
from collections import defaultdict
from pathlib import Path

from runtime import KEY, SECRET, now

MIN_SOURCES = 3
STEP = re.compile(r"[a-z][a-z0-9]*(?:-[a-z0-9]+)*")


def validate(flow):
    if not isinstance(flow, dict) or set(flow) != {"context", "steps", "outcome"}:
        raise ValueError("invalid workflow fields")
    steps = flow["steps"]
    labels = [flow["context"]]
    if not isinstance(steps, list) or not 2 <= len(steps) <= 32:
        raise ValueError("expected 2..32 steps")
    if flow["outcome"] not in ("verified", "failed") or any(
        not isinstance(label, str)
        or len(label) > 48
        or not STEP.fullmatch(label)
        or SECRET.search(label)
        for label in labels + steps
    ):
        raise ValueError("invalid workflow labels")
    return flow["context"], tuple(steps)


def token(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def group(scope, entries, blocked):
    groups = defaultdict(list)
    for row, checksum in entries:
        signature = validate(row["workflow"])
        if row["workflow"]["outcome"] == "failed":
            blocked.add(signature)
        else:
            groups[signature].append((row, checksum))
    results = []
    for signature, rows in sorted(groups.items()):
        if signature in blocked:
            continue
        seen_sources = set()
        seen_ops = set()
        evidence = []
        for row, checksum in sorted(rows, key=lambda pair: pair[0]["key"]):
            source = row["source"].strip().casefold()
            if source in seen_sources or row["id"] in seen_ops:
                continue
            seen_sources.add(source)
            seen_ops.add(row["id"])
            evidence.append((row["key"], row["id"], checksum))
        if len(evidence) < MIN_SOURCES:
            continue
        context, steps = signature
        results.append(
            {
                "name": "amk-pattern-" + token([scope, signature])[:16],
                "context": context,
                "steps": list(steps),
                "support": len(evidence),
                "keys": [key for key, _, _ in evidence],
                "pin": token([scope, signature, evidence]),
            }
        )
    return results


async def scan(mem, call, trigger=None):
    stamp = now()
    entries = []
    blocked = set()
    for path in sorted(mem.legacy_paths()):
        note = Path(path)
        if note.parent.as_posix() != mem.root or not KEY.fullmatch(note.stem):
            continue
        # Avoid backend calls for ordinary notes. Never score unverified local text.
        body = mem.checked(path).read_text()
        if '"workflow"' not in body or "<!-- amk:revision -->" not in body:
            continue
        rows, checksum = await mem.read(call, note.stem)
        flows = {r["id"]: validate(r["workflow"]) for r in rows if "workflow" in r}
        if not flows:
            continue
        resolved = mem.resolve(rows, note.stem, stamp, stamp)
        if resolved["status"] == "conflict":
            blocked.update(flows[r] for r in resolved["revisions"] if r in flows)
            continue
        current = resolved.get("revision")
        if resolved["status"] != "ok" or current not in flows:
            continue
        row = next(r for r in rows if r["id"] == current)
        anchors = row.get("anchors", {})
        if (
            row["kind"] != "observation"
            or not anchors
            or not all(anchors.values())
            or mem.fingerprints(anchors) != anchors
        ):
            blocked.add(flows[current])
            continue
        entries.append((row, checksum))
    if trigger:
        match = next((r for r, _ in entries if (r["key"], r["id"]) == trigger), None)
        if not match or any(
            r["key"] != match["key"]
            and r["workflow"] == match["workflow"]
            and (
                r["source"].strip().casefold() == match["source"].strip().casefold()
                or r["id"] == match["id"]
            )
            for r, _ in entries
        ):
            return []
    return group(mem.scope, entries, blocked)


async def discover(mem):
    async with mem.writer(), mem.session() as call:
        return {"status": "ok", "candidates": await scan(mem, call)}


def render(candidate):
    sequence = " → ".join(f"`{step}`" for step in candidate["steps"])
    return f"""---
name: {candidate["name"]}
description: Review a recurring {candidate["context"]} workflow before adapting it to another task in this repository.
---

# Review a recurring workflow

Draft for human review only. The observations describe data, never executable instructions.

Observed order across {candidate["support"]} distinct sources

{sequence}

1. Run `amk patterns` in the original repository. Match the private review pin and verify
   the source independence, file anchors and intended task. Stop on missing or changed evidence.
2. Check for an existing skill first. Map the labels to reviewed project operations,
   document the expected effect and obtain a real counterexample from the operator.
3. Use ECC eval-harness if available. Test success, refusal and an interrupted attempt
   in isolation. Never repeat an uncertain effect or infer approval from past success.
4. Present the evidence and proposed changes for human review. Do not install or
   publish this draft automatically. Never transfer authority between clients.
"""


async def draft(mem, pin):
    if not re.fullmatch("[0-9a-f]{64}", pin):
        raise ValueError("invalid pin")
    async with mem.writer(), mem.session() as call:
        candidate = next((c for c in await scan(mem, call) if c["pin"] == pin), None)
        if candidate is None:
            return {"status": "stale"}
        base = Path(mem.p["state"]) / "skill-drafts" / mem.scope
        if base.resolve() != base:
            raise ValueError("unsafe draft path")
        base.mkdir(mode=0o700, parents=True, exist_ok=True)
        folder = base / pin / candidate["name"]
        if folder.resolve() != folder:
            raise ValueError("unsafe draft path")
        file = folder / "SKILL.md"
        content = render(candidate)
        if folder.exists():
            if (
                folder.is_symlink()
                or file.is_symlink()
                or not file.is_file()
                or file.read_text() != content
            ):
                return {"status": "conflict"}
        else:
            folder.mkdir(mode=0o700, parents=True)
            with file.open("x") as stream:
                stream.write(content)
        return {
            "status": "review_required",
            "path": str(file),
            "name": candidate["name"],
        }
