"""Publish manually reviewed generalizations. Keep all provenance outside the vault."""

import hashlib
import json
import re
import time
import uuid
from pathlib import Path


def directory(mem):
    realm = hashlib.sha256(str(mem.vault).encode()).hexdigest()
    folder = Path(mem.p["state"]) / "publication" / realm
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    return folder


def fingerprint(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def source_valid(mem, source):
    path = mem.vault / source["path"]
    marker = Path(mem.p["state"]) / ("forgotten-" + source["marker"])
    return (
        path.resolve() == path
        and path.is_file()
        and not marker.exists()
        and fingerprint(path) == source["hash"]
    )


def public_path(mem, slug):
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]{0,62}", slug):
        raise ValueError("invalid publication slug")
    name = f"Global/Reviewed/{slug}.md"
    path = mem.vault / name
    if path.resolve() != path:
        raise ValueError("invalid destination")
    return name


def visible(mem, name):
    if not name.startswith("Global/Reviewed/"):
        return True
    manifest = directory(mem) / (Path(name).stem + ".json")
    if not manifest.is_file():
        return False
    data = json.loads(manifest.read_text())
    content = (mem.vault / name).read_text()
    content = re.sub(r"\A---\n.*?\n---\n", "", content, count=1, flags=re.S).strip()
    if content != f"# {Path(name).stem}\n\n{data['summary']}":
        return False
    return data["path"] == name and all(
        source_valid(mem, source) for source in data["sources"]
    )


def drafts(mem):
    folder = directory(mem)
    for path in folder.glob("draft-*.pending"):
        if path.stat().st_mtime < time.time() - 86400:
            path.unlink(missing_ok=True)
    return folder


async def stage(mem, other, slug, summary, keys):
    from runtime import SECRET, now

    if (
        mem.scope == other.scope
        or mem.vault != other.vault
        or mem.p["project"] != other.p["project"]
    ):
        raise ValueError("two different bindings to the same vault required")
    if (
        len(keys) != 2
        or not 8 <= len(summary) <= 400
        or SECRET.search(summary)
        or re.search(r"[\\n/\\\\`<>\\[\\]]", summary)
    ):
        raise ValueError(
            "provide a short standalone generalization without paths, links or markup"
        )
    path = public_path(mem, slug)
    sources = []
    evidence_ids = set()
    for client, key in zip((mem, other), keys):
        async with client.session() as call:
            rows, checksum = await client.read(call, key)
            stamp = now()
            current = client.resolve(rows, key, stamp, stamp)
            row = next((r for r in rows if r["id"] == current.get("revision")), {})
            if (
                not checksum
                or row.get("kind") != "decision"
                or row.get("anchors")
                or len(rows) != 1
                or row.get("valid_to")
            ):
                raise ValueError(
                    "publication requires two current stable primary decisions"
                )
            evidence_ids.add(row["source"])
            if any(
                value.casefold() in (slug + " " + summary).casefold()
                for value in (client.scope, row["source"], key)
            ):
                raise ValueError("private source identifier in summary")
            identifier = f"{client.root}/{key}.md"
            sources.append(
                dict(
                    path=identifier,
                    hash=fingerprint(client.checked(identifier)),
                    marker=client.purge_marker(key).name.removeprefix("forgotten-"),
                )
            )
    if len(evidence_ids) != 2:
        raise ValueError("independent evidence required")
    draft_id = str(uuid.uuid4())
    draft = drafts(mem) / f"draft-{draft_id}.pending"
    with draft.open("x") as stream:
        json.dump(dict(path=path, summary=summary, sources=sources), stream)
    return dict(status="pending", id=draft_id, path=path, summary=summary)


def draft_file(mem, identifier):
    return drafts(mem) / f"draft-{uuid.UUID(identifier)}.pending"


async def publish(mem, draft, approved):
    async with mem.writer(), mem.session() as call:
        data = json.loads(draft.read_text())
        if data != approved or not all(
            source_valid(mem, src) for src in data["sources"]
        ):
            return {"status": "stale"}
        slug = Path(data["path"]).stem
        path = public_path(mem, slug)
        manifest = directory(mem) / (slug + ".json")
        if (mem.vault / path).exists():
            return {"status": "conflict"}
        if manifest.exists() and json.loads(manifest.read_text()) != data:
            return {"status": "conflict"}
        if not manifest.exists():
            with manifest.open("x") as stream:
                json.dump(data, stream)
        await call(
            "bm_write",
            identifier=path,
            content=f"# {slug}\n\n{data['summary']}\n",
            overwrite=False,
        )
        draft.unlink()
        return dict(status="published", path=path)


def dependents(mem, identifier):
    for manifest in directory(mem).iterdir():
        if manifest.suffix not in (".json", ".pending"):
            continue
        data = json.loads(manifest.read_text())
        if any(s["path"] == identifier for s in data["sources"]):
            yield manifest, data
