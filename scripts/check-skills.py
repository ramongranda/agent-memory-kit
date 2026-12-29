"""Probe local skill discovery. No model or hosted turn is requested."""

import argparse
import json
import re
import subprocess
import tempfile
from pathlib import Path

from skills import ROOT, catalog, destinations, sync


def codex():
    proc = subprocess.Popen(
        ["codex", "app-server"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
    )
    try:

        def request(index, method, params):
            event = {"method": method, "params": params}
            if index:
                event["id"] = index
            print(json.dumps(event), file=proc.stdin, flush=True)
            if index:
                for line in proc.stdout:
                    reply = json.loads(line)
                    if reply.get("id") == index:
                        return reply["result"]
                raise RuntimeError("Codex disconnected")

        request(
            1, "initialize", {"clientInfo": {"name": "skill_check", "version": "1"}}
        )
        request(None, "initialized", {})
        result = request(
            2, "skills/list", {"cwds": [str(Path.cwd())], "forceReload": True}
        )
        return {
            s["name"] for s in result["data"][0]["skills"] if s.get("enabled", True)
        }
    finally:
        proc.terminate()
        proc.wait(timeout=10)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--skyvektor", type=Path)
    parser.add_argument("client", choices=destinations())
    args = parser.parse_args()
    pack = catalog(ROOT, "amk")
    if args.skyvektor:
        pack.update(catalog(args.skyvektor.resolve(), "skyvektor"))
    sync(pack, [destinations()[args.client]], "check")
    if args.client == "claude":
        print("Claude profile files verified. Runtime discovery untested.")
        return
    if args.client == "codex":
        found = codex()
    elif args.client == "opencode":
        # Large catalogs can be truncated when this client exits with a pipe pending.
        with tempfile.TemporaryFile() as output:
            subprocess.run(
                ["opencode", "debug", "skill", "--pure"],
                stdout=output,
                check=True,
                timeout=30,
            )
            output.seek(0)
            found = {s["name"] for s in json.load(output)}
    else:
        output = subprocess.check_output(
            ["copilot", "skill", "list"], text=True, timeout=30
        )
        found = set(
            re.findall(r"^\s*((?:skyvektor|amk)-[a-z-]+)\s+-", output, re.MULTILINE)
        )
    missing = set(pack) - found
    if missing:
        raise SystemExit("Missing skills: " + ", ".join(sorted(missing)))
    print(f"{args.client} discovered {len(pack)} skills")


if __name__ == "__main__":
    main()
