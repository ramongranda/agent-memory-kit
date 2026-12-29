"""Probe two independent Basic Memory stdio sessions in a disposable local home."""
import argparse
import asyncio
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import re
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--isolated", required=True, action="store_true")
    parser.add_argument("--project", default="atlas-lab")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]*", args.project):
        parser.error("invalid project name")
    binary = shutil.which("basic-memory")
    if not binary:
        parser.exit(1, "basic-memory unavailable\n")
    with tempfile.TemporaryDirectory(prefix="amk-lab-") as directory:
        env = {"HOME": directory, "PATH": os.defpath, "LANG": "C.UTF-8",
               "BASIC_MEMORY_NO_PROMOS": "1", "HF_HUB_OFFLINE": "1"}
        vault = Path(directory, "vault")
        vault.mkdir()
        subprocess.run([binary, "project", "add", args.project, str(vault), "--local"],
                       env=env, cwd=directory, check=True, stdout=sys.stderr, timeout=60)
        # Use the same MCP client library that the uv-installed server depends on.
        interpreter = Path(binary).resolve().with_name("python")
        subprocess.run([interpreter, __file__, "--worker", binary, args.project],
                       env=env, cwd=directory, check=True, timeout=90)


async def probe(binary, project):
    from mcp import ClientSession, StdioServerParameters
    from mcp.client.stdio import stdio_client
    params = StdioServerParameters(command=binary, args=["mcp", "--project", project], env=dict(os.environ))
    identifier = "Projects/atlas/Decision.md"
    marker = "atlas-fixture-compat"
    for phase in ("write", "read"):
        async with stdio_client(params) as (reader, writer), ClientSession(reader, writer) as session:
            await session.initialize()
            async def call(tool, **kwargs):
                response = await session.call_tool(tool, dict(project=project, output_format="json", **kwargs))
                if response.is_error:
                    raise RuntimeError(f"{tool} failed")
                return response.structured_content
            if phase == "write":
                await call("bm_write", identifier=identifier, content=f"# Decision\n\n{marker}", overwrite=False)
            else:
                found = await call("bm_search", query="Decision", mode="text")
                note = await call("bm_read", identifier=identifier)
                await call("bm_context", identifier=identifier, depth=1)
                if marker not in json.dumps(found) or marker not in note["content"] or not note["checksum"]:
                    raise RuntimeError("Cross-session evidence missing")
    print(json.dumps({"project": project, "cross_session_recall": "pass", "mode": "text"}))


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--worker":
        asyncio.run(probe(*sys.argv[2:]))
    else:
        main()
