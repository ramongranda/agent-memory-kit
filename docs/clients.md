# Connecting MCP clients

All clients should start the same local Basic Memory server with the same project name:

```text
~/.local/bin/basic-memory mcp --project global
```

Use the full absolute path in client configuration. The installer detects Codex and GitHub Copilot and sets them up automatically. Other clients can use the examples below.

## Codex

The installer uses Codex's user-level configuration. The equivalent TOML entry is:

```toml
[mcp_servers.basic-memory]
command = "/home/USER/.local/bin/basic-memory"
args = ["mcp", "--project", "global"]
env = { BASIC_MEMORY_NO_PROMOS = "1" }
```

Check it with `codex mcp list`.

## GitHub Copilot CLI and VS Code

Copilot's native user-level MCP file is `~/.copilot/mcp-config.json`. The Copilot harness used by GitHub Copilot in VS Code can use this same user-level file.

```json
{
  "mcpServers": {
    "basic-memory": {
      "type": "stdio",
      "command": "/home/USER/.local/bin/basic-memory",
      "args": ["mcp", "--project", "global"],
      "env": {
        "BASIC_MEMORY_NO_PROMOS": "1"
      },
      "tools": ["*"]
    }
  }
}
```

The installer merges this entry without replacing other MCP servers. If an entry named `basic-memory` already exists with different settings, it leaves it unchanged.

## Claude Code

```bash
claude mcp add --scope user basic-memory -- \
  "$HOME/.local/bin/basic-memory" mcp --project global
```

## Claude Desktop

Add this entry to `mcpServers` in the Claude Desktop configuration file for your operating system:

```json
{
  "mcpServers": {
    "basic-memory": {
      "command": "/home/USER/.local/bin/basic-memory",
      "args": ["mcp", "--project", "global"],
      "env": {
        "BASIC_MEMORY_NO_PROMOS": "1"
      }
    }
  }
}
```

## Cursor

Add the same `basic-memory` command under `mcpServers` in Cursor's global MCP configuration (`~/.cursor/mcp.json`). Use the `stdio` type, absolute command path, and the same arguments shown in the Copilot example.

## Other MCP clients

For a stdio client, configure:

- Command: the absolute path to `basic-memory` (usually `~/.local/bin/basic-memory`).
- Arguments: `mcp --project global`.
- Environment: `BASIC_MEMORY_NO_PROMOS=1`.

Each client has its own global-instructions mechanism. Render the managed section with the intended Basic Memory project name `cargo run --locked -p amk-setup --bin amk-setup -- instructions PATH_TO_CLIENT_RULES templates/shared-memory-instructions.md --project global` so the agent knows to search and update shared memory. Installing an MCP server alone does not guarantee that an agent will use it in every session.
