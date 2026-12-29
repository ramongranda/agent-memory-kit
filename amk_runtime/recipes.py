"""Store recipe references; recompute their evidence from the current source notes."""

import json

from runtime import KEY, SECRET, encode, now


def filename(mem, name):
    if not KEY.fullmatch(name):
        raise ValueError("invalid recipe name")
    path = f"{mem.root}/Recipes/{name}.md"
    mem.checked(path)
    return path


async def propose(mem, name, keys, counterexample, steps=None):
    if steps is not None:
        required = {
            "condition",
            "diagnosis",
            "failed_attempt",
            "solution",
            "verification",
        }
        if set(steps) != required or any(
            not isinstance(value, str)
            or not value.strip()
            or len(value) > 300
            or SECRET.search(value)
            for value in steps.values()
        ):
            raise ValueError("invalid or sensitive recipe fields")
    if (
        not 2 <= len(set(keys)) == len(keys) <= 5
        or not counterexample.strip()
        or len(counterexample) > 300
        or SECRET.search(counterexample)
    ):
        raise ValueError(
            "provide two to five independent keys and a short counterexample"
        )
    path = filename(mem, name)
    async with mem.writer(), mem.session() as call:
        evidence = []
        sources = set()
        stamp = now()
        for key in keys:
            rows, checksum = await mem.read(call, key)
            result = mem.resolve(rows, key, stamp, stamp)
            if result["status"] != "ok" or result["source"] in sources:
                return {"status": "insufficient_evidence"}
            row = next(r for r in rows if r["id"] == result["revision"])
            if row["kind"] not in {"observation", "decision"} or (
                row.get("anchors")
                and mem.fingerprints(row["anchors"]) != row["anchors"]
            ):
                return {"status": "insufficient_evidence"}
            sources.add(result["source"])
            evidence.append(
                dict(key=key, revision=result["revision"], checksum=checksum)
            )
        manifest = dict(evidence=evidence, counterexample=counterexample)
        if steps:
            manifest["steps"] = steps
        content = f"# {name}\n\n<!-- amk:recipe -->\n```json\n{encode(manifest)}\n```\n"
        await call("bm_write", identifier=path, content=content, overwrite=False)
        return {"status": "proposed", "name": name}


async def review(mem, name, call=None):
    if call is None:
        async with mem.session() as session_call:
            return await review(mem, name, call=session_call)
    path = filename(mem, name)
    if not mem.checked(path).exists():
        return {"status": "empty"}
    raw = await call("bm_read", identifier=path)
    manifest = json.loads(
        raw["content"]
        .split("<!-- amk:recipe -->\n```json\n", 1)[1]
        .split("\n```", 1)[0]
    )
    items = []
    stamp = now()
    for item in manifest["evidence"]:
        rows, checksum = await mem.read(call, item["key"])
        if checksum != item["checksum"]:
            return {"status": "stale"}
        current = mem.resolve(rows, item["key"], stamp, stamp)
        if current.get("revision") != item["revision"]:
            return {"status": "stale"}
        revision = next(row for row in rows if row["id"] == item["revision"])
        if (
            revision.get("anchors")
            and mem.fingerprints(revision["anchors"]) != revision["anchors"]
        ):
            return {"status": "stale"}
        items.append(current)
    return dict(
        status="review",
        evidence=items,
        counterexample=manifest["counterexample"],
        **({"steps": manifest["steps"]} if "steps" in manifest else {}),
    )
