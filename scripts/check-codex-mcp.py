"""Inspect a Codex listing without printing client configuration or secrets."""
import json
import sys

binary, project = sys.argv[1:]
servers = json.load(sys.stdin)
if not isinstance(servers, list):
    sys.exit("Unexpected Codex MCP listing")
for server in servers:
    if server.get("name") != "basic-memory":
        continue
    transport = server.get("transport") or {}
    if (server.get("enabled") is not True or transport.get("type") != "stdio"
            or transport.get("command") != binary
            or transport.get("args") != ["mcp", "--project", project]):
        sys.exit("Existing Codex basic-memory entry differs in status, command, or project")
    print("configured")
    break
else:
    print("absent")
