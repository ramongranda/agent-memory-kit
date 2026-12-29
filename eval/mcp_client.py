"""Cross-client acceptance scenario. Parent supplies an isolated bound checkout."""

import asyncio
import json
import os
import sys
import uuid
from pathlib import Path

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

APP = Path(__file__).resolve().parents[1] / "amk_runtime/app.py"


async def run():
    params = StdioServerParameters(
        command=sys.executable, args=[str(APP), "mcp"], env=dict(os.environ)
    )
    if sys.argv[1:] in (["pilot-history"], ["pilot-log"], ["pilot-status"], ["record"], ["resolve-conflict"], ["regressions"], ["brief"]):
        tool = "amk_" + sys.argv[1].replace("-", "_")
        async with stdio_client(params) as (r, w), ClientSession(r, w) as session:
            await session.initialize()
            response = await session.call_tool(tool, json.load(sys.stdin))
            assert not response.is_error, response.content
            print(response.content[0].text)
        return
    for phase in ("first", "second"):
        async with stdio_client(params) as (r, w), ClientSession(r, w) as s:
            await s.initialize()
            assert "amk_brief" in [t.name for t in (await s.list_tools()).tools]

            async def call(name, **kwargs):
                response = await s.call_tool(name, kwargs)
                assert not response.is_error, response.content
                return json.loads(response.content[0].text)

            if phase == "first":
                common = dict(
                    key="mcp-contract",
                    text="Use Atlas",
                    reason="contract",
                    source="fixture:03",
                    op=str(uuid.uuid4()),
                )
                assert (await call("amk_record", **common))["status"] == "created"
                assert (
                    await call(
                        "amk_record",
                        **dict(
                            common,
                            key="mcp-fix",
                            source="fixture:04",
                            op=str(uuid.uuid4()),
                        ),
                    )
                )["status"] == "created"
            else:
                result = await call("amk_brief", task="mcp-contract")
                assert any(x.get("key") == "mcp-contract" for x in result["items"]), (
                    result
                )
                item = next(
                    x for x in result["items"] if x.get("key") == "mcp-contract"
                )
                expanded = await call(
                    "amk_expand",
                    **{k: item[k] for k in ("key", "revision", "checksum")},
                )
                assert expanded["revision"]["source"] == "fixture:03"
    print("PASS independent AMK MCP clients")


asyncio.run(run())
