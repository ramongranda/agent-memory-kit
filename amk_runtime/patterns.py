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


def shorter(signature):
    context, steps = signature
    return {
        (context, steps[:i] + steps[i + 1 :])
        for i, step in enumerate(steps)
        if step in {"inspect", "check-status"} and len(steps) > 2
    }


def owners(root, context):
    matches = {}
    base = Path(root) / "skills"
    if base.is_symlink() or not base.is_dir():
        return matches
    for folder in sorted(base.iterdir()):
        file = folder / "SKILL.md"
        if (
            folder.is_symlink()
            or not STEP.fullmatch(folder.name)
            or file.is_symlink()
            or not file.is_file()
            or file.stat().st_size > 65536
        ):
            continue
        data = file.read_bytes()
        lines = data.decode("utf-8", errors="replace").splitlines()
        if lines[:2] != ["---", "name: " + folder.name]:
            continue
        for line in lines:
            marker = re.fullmatch(r"<!-- amk-context: ([a-z0-9-]+)([*]?) -->", line)
            if marker and (
                context == marker[1] or marker[2] and context.startswith(marker[1])
            ):
                matches[folder.name] = hashlib.sha256(data).hexdigest()
    return matches


def group(scope, entries, blocked, root=None):
    groups = defaultdict(list)
    for row, checksum in entries:
        signature = validate(row["workflow"])
        if row["workflow"]["outcome"] == "failed":
            blocked.add(signature)
        else:
            groups[signature].append((row, checksum))
    # Compare only observed pairs, never join through a chain of neighbours.
    pairs = sorted(
        (base, sig) for sig in groups for base in shorter(sig) if base in groups
    )
    results = []
    for signature, variant in [(sig, None) for sig in sorted(groups)] + pairs:
        if signature in blocked or variant in blocked:
            continue
        rows = groups[signature] + (groups[variant] if variant else [])
        if variant and any(
            signature in shorter(b) or b in shorter(variant) for b in blocked
        ):
            continue
        seen_sources = set()
        seen_ops = set()
        evidence = []
        represented = set()
        for row, checksum in sorted(rows, key=lambda pair: pair[0]["key"]):
            source = row["source"].strip().casefold()
            if source in seen_sources or row["id"] in seen_ops:
                continue
            seen_sources.add(source)
            seen_ops.add(row["id"])
            represented.add(validate(row["workflow"]))
            evidence.append((row["key"], row["id"], checksum))
        if len(evidence) < MIN_SOURCES or (variant and len(represented) != 2):
            continue
        context, steps = signature
        matches = owners(root, context) if root else {}
        identity = [scope, signature]
        if variant or matches:
            identity.extend([variant, matches])
        results.append(
            {
                "name": "amk-pattern-" + token(identity)[:16],
                "context": context,
                "steps": list(steps),
                "variant": list(variant[1]) if variant else None,
                "review_existing": sorted(matches),
                "support": len(evidence),
                "keys": [key for key, _, _ in evidence],
                "pin": token([*identity, evidence]),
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
    return group(mem.scope, entries, blocked, mem.p["worktree"])


async def discover(mem):
    async with mem.writer(), mem.session() as call:
        return {"status": "ok", "candidates": await scan(mem, call)}


def render(candidate):
    sequence = " → ".join(f"`{step}`" for step in candidate["steps"])
    if candidate.get("variant"):
        sequence += "\n\nAlso observed\n\n" + " → ".join(
            f"`{step}`" for step in candidate["variant"]
        )
        sequence += "\n\nCompare both paths. Preserve every required check."
    if candidate.get("review_existing"):
        sequence += (
            "\n\nReview existing skills before creating another one: "
            + ", ".join(candidate["review_existing"])
        )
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
