"""Forward stdio in the disposable hosted lab and record only the MCP tool names."""

import json
import subprocess
import sys
from pathlib import Path

here = Path(__file__).resolve().parent
proc = subprocess.Popen(
    [(here / "launcher").read_text(), *sys.argv[1:]], stdin=subprocess.PIPE
)
try:
    for line in sys.stdin.buffer:
        packet = json.loads(line)
        if packet.get("method") == "tools/call":
            with (here / "calls").open("a") as calls:
                calls.write(packet["params"]["name"] + "\n")
        proc.stdin.write(line)
        proc.stdin.flush()
finally:
    proc.stdin.close()
    sys.exit(proc.wait(timeout=15))
