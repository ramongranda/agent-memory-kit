"""Verify paginated timelines across a CLI invocation and a persistent MCP session."""

import asyncio
import json
import os
import subprocess
import sys
import uuid
from datetime import datetime, timedelta, timezone
from pathlib import Path

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

APP = Path(__file__).resolve().parents[1] / "amk_runtime/app.py"
KEY = "timeline-pages"


def instant(day):
    return (datetime(2025, 1, 1, tzinfo=timezone.utc) + timedelta(days=day)).isoformat()


async def run(scope):
    sections = []
    for day in [*range(0, 100, 2), 24]:
        row = dict(
            id=str(uuid.uuid4()),
            key=KEY,
            scope=scope,
            text=f"Decision {day}",
            reason="fixture",
            source="fixture:pages",
            files=[],
            kind="decision",
            recorded_at="2024-01-01T00:00:00Z",
            valid_from=instant(day),
            valid_to=instant(day + 1),
            supersedes=[],
        )
        sections.append("<!-- amk:revision -->\n```json\n" + json.dumps(row) + "\n```")
    subprocess.run(
        [
            "basic-memory",
            "tool",
            "write",
            "--project",
            "atlas-lab",
            "--identifier",
            f"Projects/{scope}/{KEY}.md",
            "--title",
            KEY,
        ],
        input="\n\n".join(sections),
        text=True,
        capture_output=True,
        check=True,
    )
    query = dict(key=KEY, start=instant(0), end=instant(100))
    first = json.loads(
        subprocess.check_output(
            [sys.executable, APP, "timeline"],
            input=json.dumps(dict(query, limit=10)),
            text=True,
        )
    )
    params = StdioServerParameters(
        command=sys.executable, args=[str(APP), "mcp"], env=dict(os.environ)
    )
    async with stdio_client(params) as (r, w), ClientSession(r, w) as session:
        await session.initialize()

        async def call(name, args):
            reply = await session.call_tool(name, args)
            assert not reply.is_error, reply.content
            return json.loads(reply.content[0].text)

        full = await call("amk_timeline", dict(query, known_at=first["known_at"]))
        assert len(full["segments"]) == 100 and "next_cursor" not in full
        assert {s["status"] for s in full["segments"]} == {"ok", "empty", "conflict"}
        page = first
        segments = []
        for number in range(10):
            assert len(page["segments"]) == 10 and page["known_at"] == full["known_at"]
            segments.extend(page["segments"])
            if number < 9:
                page = await call(
                    "amk_timeline", dict(query, cursor=page["next_cursor"])
                )
        assert page["next_cursor"] is None and segments == full["segments"]
        updated = await call(
            "amk_record",
            dict(
                key=KEY,
                text="New decision",
                reason="fixture",
                source="fixture:edit",
                op=str(uuid.uuid4()),
                base=full["checksum"],
            ),
        )
        assert updated["status"] == "updated"
        stale = await call("amk_timeline", dict(query, cursor=first["next_cursor"]))
        assert stale == {"status": "stale", "checksum": updated["checksum"]}
    print("PASS 100 segments in ten pages and concurrent-edit detection")


asyncio.run(run(sys.argv[1]))
