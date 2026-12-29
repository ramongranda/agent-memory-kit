"""Disposable CLI + MCP proof for unregistered workflow candidates."""

import asyncio
import json
import shutil
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "amk_runtime/app.py"


def check_grouping():
    sys.path.insert(0, str(APP.parent))
    import patterns

    flow = {"context": "build", "steps": ["lint", "compile"], "outcome": "verified"}
    rows = [
        ({"key": str(i), "source": str(i), "id": str(i), "workflow": flow}, "hash")
        for i in range(3)
    ]
    assert patterns.group("a", rows, set()) != patterns.group("b", rows, set())
    assert not patterns.group("a", rows, {patterns.validate(flow)})
    for step in ["inspect", "check-status", "execute", "approve"]:
        alternate = dict(flow, steps=["lint", step, "compile"])
        mixed = rows[:2] + [(dict(rows[2][0], workflow=alternate), "hash")]
        proposals = patterns.group("a", mixed, set())
        if step in {"inspect", "check-status"}:
            assert len(proposals) == 1 and proposals[0]["variant"] == alternate["steps"]
            assert not patterns.group("a", mixed, {patterns.validate(alternate)})
            assert not patterns.group("a", mixed, {patterns.validate(flow)})
        else:
            assert not proposals
    for change in [
        {"id": "0"},
        {"source": " 1 "},
        {"workflow": dict(flow, context="other")},
        {"workflow": dict(flow, steps=["compile", "lint"])},
        {"workflow": dict(flow, outcome="failed")},
    ]:
        assert not patterns.group(
            "a", rows[:2] + [(rows[2][0] | change, "hash")], set()
        )
    for steps in [["lint"], ["lint", "run shell"], ["lint", "../raw"], ["lint"] * 33]:
        try:
            patterns.validate(dict(flow, steps=steps))
        except ValueError:
            continue
        raise AssertionError("unsafe workflow accepted")


async def exercise(home):
    repo = home / "repo"
    repo.mkdir()
    anchor = repo / "fixture.txt"
    anchor.write_text("original")
    backend = Path(shutil.which("basic-memory")).absolute()
    env = {
        "HOME": str(home),
        "PATH": str(backend.parent) + ":/usr/bin:/bin",
        "LANG": "C.UTF-8",
        "HF_HUB_OFFLINE": "1",
        "BASIC_MEMORY_NO_PROMOS": "1",
        "AMK_RESOLVER": str(ROOT / "target/debug/amk"),
    }

    def run(*cmd, data=None):
        return subprocess.run(
            cmd,
            env=env,
            cwd=repo,
            input=json.dumps(data) if data is not None else "",
            capture_output=True,
            check=True,
            text=True,
            timeout=90,
        ).stdout

    def cli(*args, data=None):
        return json.loads(run(sys.executable, APP, *args, data=data))

    run("git", "init", "-q")
    vault = home / "vault"
    vault.mkdir()
    run(backend, "project", "add", "pattern-lab", vault, "--local")
    cli("bind", "--project", "pattern-lab")
    run(sys.executable, APP, "mcp")  # EOF must close the backend cleanly.
    params = StdioServerParameters(
        command=sys.executable, args=[str(APP), "mcp"], cwd=str(repo), env=env
    )
    async with stdio_client(params) as (r, w), ClientSession(r, w) as session:
        await session.initialize()

        async def call(tool, **body):
            result = await session.call_tool(tool, body)
            assert not result.is_error, tool
            return json.loads(result.content[0].text)

        async def candidates():
            return (await call("amk_patterns"))["candidates"]

        def observation(i):
            return {
                "key": f"sample.{i}",
                "text": "private-marker",
                "reason": "synthetic test",
                "source": f"independent:{i}",
                "op": str(uuid.uuid4()),
                "files": [anchor.name],
                "kind": "observation",
                "workflow": {
                    "context": "translation",
                    "steps": ["inspect", "transform", "verify"],
                    "outcome": "verified",
                },
            }

        one = observation(1)
        first = await call("amk_record", **one)
        assert first["status"] == "created"
        assert (await call("amk_record", **one))["status"] == "unchanged"
        assert (
            await call(
                "amk_record",
                **dict(one, workflow=dict(one["workflow"], outcome="failed")),
            )
        )["status"] == "conflict"
        await call("amk_record", **observation(2))
        assert not await candidates()
        third = await call("amk_record", **observation(3))
        proposal = third["skill_proposal"]
        assert proposal["support"] == 3 and await candidates() == [proposal]
        assert "private-marker" not in json.dumps(proposal)
        pin = proposal["pin"]
        assert cli("patterns")["candidates"] == [proposal]
        draft = cli("draft-skill", pin)
        path = Path(draft["path"])
        assert path.is_relative_to(home) and not path.is_relative_to(repo)
        assert "private-marker" not in path.read_text()
        assert "transform" in path.read_text()
        assert cli("draft-skill", pin) == draft
        path.write_text("human edit")
        assert cli("draft-skill", pin)["status"] == "conflict"
        assert path.read_text() == "human edit"
        duplicate = observation(9)
        duplicate["source"] = " INDEPENDENT:1 "
        assert "skill_proposal" not in await call("amk_record", **duplicate)
        assert await candidates() == [proposal]
        anchor.write_text("changed")
        assert not await candidates()
        assert cli("draft-skill", pin)["status"] == "stale"
        anchor.write_text("original")
        assert await candidates() == [proposal]
        failed = observation(4)
        failed["workflow"]["outcome"] = "failed"
        await call("amk_record", **failed)
        assert not await candidates()
        print(
            "PASS scoped observation, retry, threshold, redaction, draft, stale anchors and negative feedback"
        )


if __name__ == "__main__":
    check_grouping()
    with tempfile.TemporaryDirectory() as tmp:
        asyncio.run(exercise(Path(tmp)))
