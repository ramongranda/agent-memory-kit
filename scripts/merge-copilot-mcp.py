#!/usr/bin/env python3
"""Add the Basic Memory stdio server to Copilot's portable MCP JSON safely."""

from __future__ import annotations

import argparse
import json
import shutil
from pathlib import Path


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("config", type=Path)
    parser.add_argument("command")
    parser.add_argument("project")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()

    path = args.config.expanduser()
    expected = {
        "type": "stdio",
        "command": args.command,
        "args": ["mcp", "--project", args.project],
        "env": {"BASIC_MEMORY_NO_PROMOS": "1"},
        "tools": ["*"],
    }
    if path.exists():
        try:
            config = json.loads(path.read_text(encoding="utf-8"))
        except json.JSONDecodeError as error:
            parser.error(f"cannot safely merge invalid JSON in {path}: {error}")
        if not isinstance(config, dict):
            parser.error(f"expected a JSON object in {path}; leaving it unchanged")
    else:
        config = {}

    servers = config.setdefault("mcpServers", {})
    if not isinstance(servers, dict):
        parser.error(f"mcpServers in {path} is not a JSON object; leaving it unchanged")

    current = servers.get("basic-memory")
    if current is not None:
        same_server = (
            isinstance(current, dict)
            and current.get("type", "stdio") in {"stdio", "local"}
            and current.get("command") == expected["command"]
            and current.get("args") == expected["args"]
            and current.get("env", {}) == expected["env"]
            and current.get("tools", ["*"]) == expected["tools"]
        )
        if same_server:
            print(f"basic-memory already configured in {path}")
            return 0
        parser.error(
            f"{path} already defines basic-memory differently; leaving it unchanged. "
            "Review it and merge the desired command manually."
        )

    if args.check:
        return 0
    if path.exists():
        backup = path.with_name(path.name + ".agent-memory-kit.bak")
        if not backup.exists():
            shutil.copy2(path, backup)
            print(f"Backed up existing MCP configuration to {backup}")
    servers["basic-memory"] = expected
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(config, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"Added basic-memory to {path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
