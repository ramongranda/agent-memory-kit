"""Exercise the native retrieval pipeline with a measured or synthetic backend."""

import asyncio
import json
from pathlib import Path

from backend_session import Memory as RuntimeMemory


class Memory(RuntimeMemory):
    async def brief(self, task, **options):
        binary = Path(__file__).resolve().parents[1] / "target/debug/amk"
        process = await asyncio.create_subprocess_exec(
            binary, "eval-brief", stdin=asyncio.subprocess.PIPE,
            stdout=asyncio.subprocess.PIPE,
        )

        async def send(value):
            process.stdin.write(json.dumps(value).encode() + b"\n")
            await process.stdin.drain()

        try:
            async with self.session() as call:
                await send(dict(profile=self.p, args=dict(task=task, **options)))
                while line := await process.stdout.readline():
                    message = json.loads(line)
                    if "result" in message:
                        if await process.wait():
                            raise RuntimeError("native evaluation failed")
                        return message["result"]
                    try:
                        result = await call(message["tool"], **message["args"])
                    except RuntimeError:
                        await send({"error": True})
                    else:
                        await send({"result": result})
                raise RuntimeError("native evaluation ended without a packet")
        finally:
            process.stdin.close()
            if process.returncode is None:
                process.kill()
            await process.wait()
