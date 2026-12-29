"""Basic Memory test client for instrumented and historical benchmarks."""
import json
import os
import subprocess
import uuid
from contextlib import asynccontextmanager
from pathlib import Path
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

def encode(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":"))


class Memory:
    def __init__(self, profile):
        self.p = profile
        self.vault = Path(profile["vault"]).resolve(strict=True)
        self.scope = str(uuid.UUID(profile["scope"]))
        self.active_session = None
        self.root = "Projects/" + self.scope

    @asynccontextmanager
    async def session(self):
        if self.active_session is not None:
            yield self.active_session
            return
        listing = json.loads(
            subprocess.check_output(
                [self.p["backend"], "project", "list", "--local", "--json"],
                text=True,
                timeout=30,
            )
        )
        bound = next(
            (x for x in listing["projects"] if x.get("name") == self.p["project"]), {}
        )
        if (
            not bound.get("local_path")
            or Path(bound["local_path"]).expanduser().resolve() != self.vault
            or bound.get("sync")
        ):
            raise ValueError("local project binding changed or synchronization enabled")
        params = StdioServerParameters(
            command=self.p["backend"],
            args=["mcp", "--project", self.p["project"]],
            env={
                **os.environ,
                "HF_HUB_OFFLINE": "1",
                "BASIC_MEMORY_NO_PROMOS": "1",
                "BASIC_MEMORY_SEMANTIC_EMBEDDING_PROVIDER": "fastembed",
                "BASIC_MEMORY_CLOUD_MODE": "false",
            },
        )
        async with stdio_client(params) as (r, w), ClientSession(r, w) as session:
            await session.initialize()
            required = {
                "bm_search",
                "bm_context",
                "bm_read",
                "bm_write",
                "bm_edit",
                "bm_delete",
            }
            self.tools = {t.name for t in (await session.list_tools()).tools}
            if not required.issubset(self.tools):
                raise RuntimeError("Basic Memory does not expose all required tools")

            async def call(name, **args):
                result = await session.call_tool(
                    name, dict(project=self.p["project"], output_format="json", **args)
                )
                if result.is_error:
                    raise RuntimeError(f"{name} rejected request")
                data = result.structured_content
                if isinstance(data, dict) and "result" in data:
                    data = data["result"]
                if not isinstance(data, dict) or data.get("error"):
                    raise RuntimeError(f"{name} unavailable")
                return data

            yield call
