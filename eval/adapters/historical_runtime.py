"""Call the original Python baseline with the MCP connection owned by the Rust benchmark."""
import asyncio
import json
import sys

sys.path.insert(0, sys.argv[1])
from runtime import Memory


async def call(tool, **args):
    print(json.dumps({"tool": tool, "args": args}), flush=True)
    reply = json.loads(input())
    if "error" in reply:
        raise RuntimeError("evaluation backend rejected the call")
    return reply["result"]


async def main():
    print("ready", flush=True)
    for line in sys.stdin:
        request = json.loads(line)
        memory = Memory(request["profile"])
        memory.active_session = call
        packet = await memory.brief(**request["args"])
        print(json.dumps({"result": packet}), flush=True)


asyncio.run(main())
