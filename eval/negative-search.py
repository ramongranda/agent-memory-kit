"""Check the shortcut against ordinary retrieval and untrusted out-of-scope paths."""

import asyncio
import sys
import tempfile
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "amk_runtime"))
from native_brief import Memory


async def check(base):
    scope = str(uuid.uuid4())
    scoped = base / "Projects" / scope
    scoped.mkdir(parents=True)
    mem = Memory(
        dict(
            scope=scope,
            vault=str(base),
            state=str(base / "state"),
            mode="text",
            worktree=str(base),
        )
    )
    foreign = base / "Projects" / str(uuid.uuid4()) / "other.md"
    foreign.parent.mkdir()
    foreign.write_text("<!-- amk:revision -->\n")
    (scoped / "escape.md").symlink_to(foreign)
    calls = []

    async def call(name, **args):
        calls.append(name)
        return {"results": [{"file_path": str(foreign.relative_to(base))}]}

    mem.active_session = call
    mem.p["project"] = "atlas-lab"

    async def historical():
        return await mem.brief("needle", known_at="2026-03-01T12:00:00Z")

    assert (await historical())["empty_reason"] == "scope_empty" and not calls
    note = scoped / "local.md"
    note.write_text("plain legacy text")
    assert (await historical())["empty_reason"] == "no_match" and not calls
    assert (await mem.brief("needle"))["status"] == "empty" and calls == ["bm_search"]
    for body in ["<!-- amk:revision -->", "<!-- amk:recipe -->", "x" * 524289]:
        calls.clear()
        note.write_text(body)
        assert not (await historical())["items"] and calls == ["bm_search"]
    mem.p["mode"] = "hybrid"
    note.unlink()
    calls.clear()
    assert (await historical())["empty_reason"] == "scope_empty" and calls == ["bm_search"]

    note.write_text("# Notes\n\nStraße selected.")
    path = note.relative_to(base).as_posix()
    attempts = []

    async def fallback(tool, **args):
        if tool == "bm_search":
            attempts.append(args["mode"])
            if args["mode"] == "hybrid":
                raise RuntimeError("offline semantic index")
            return {"results": [{"file_path": path}]}
        assert tool == "bm_read" and args["identifier"] == path
        return {"content": note.read_text(), "checksum": "fixture"}

    mem.active_session = fallback
    packet = await mem.brief("STRASSE")
    assert attempts == ["hybrid", "text"] and packet["degraded"] == ["semantic"]
    assert packet["items"][0]["line"] == 3 and packet["items"][0]["text"] == "Straße selected."
    note.write_text("password=fixture")
    assert (await mem.brief("STRASSE"))["items"] == []


with tempfile.TemporaryDirectory() as tmp:
    asyncio.run(check(Path(tmp)))
print("PASS current, historical, hybrid, large and foreign-scope search paths")
