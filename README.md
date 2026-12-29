# Agent Memory Kit

**A local-first, shared Markdown memory vault for coding agents.** Connect Codex, GitHub Copilot, and other MCP-compatible clients to one knowledge base, then browse the same notes in Bref or any Markdown editor.

Agent Memory Kit is an installer and integration guide. It does not provide another AI model or replace your agents: it gives them a durable place to search for decisions, project conventions, environment notes, and fixes across sessions.

## Why this setup

Each agent keeps its own configuration and session history. Agent Memory Kit gives compatible agents a shared memory service and a common folder of ordinary Markdown files:

| Component | Role |
| --- | --- |
| [Basic Memory](https://github.com/basicmachines-co/basic-memory) | Local MCP server with full-text, semantic, and graph-based retrieval over Markdown notes. |
| [Bref](https://github.com/alarboulletmarin/bref) | Optional Rust desktop app for editing and browsing the vault, including links, backlinks, and a graph. |
| MCP clients | Codex, GitHub Copilot, and other clients connect to the same Basic Memory project. |
| Markdown vault | The source of truth. Notes remain readable, editable, and portable without the MCP server. |

```mermaid
flowchart LR
    Codex --> MCP[Basic Memory MCP]
    Copilot[GitHub Copilot] --> MCP
    Other[Other MCP clients] --> MCP
    MCP --> Vault[(Shared Markdown vault)]
    Bref --> Vault
    Editor[Other Markdown editors] --> Vault
```

Basic Memory is the shared retrieval layer. Bref is an optional desktop interface over the same files. Using one MCP server avoids maintaining separate copies of agent memory.

## Features

- One local Markdown vault shared by multiple agent clients.
- Basic Memory MCP tools for searching, reading, linking, and updating notes.
- Hybrid retrieval that can find relevant notes by meaning as well as wording.
- Optional Bref installation for a fast desktop note-taking and graph interface.
- Automatic MCP setup for detected Codex and GitHub Copilot CLI installations.
- Client-specific starter instructions that explain when and how to use shared memory.
- Safe, repeatable installation that preserves unrelated MCP servers and existing instructions.
- No cloud account or hosted memory service required.

## Quick start

```bash
mkdir -p "$HOME/workspaces"
git clone https://github.com/ramongranda/agent-memory-kit.git "$HOME/workspaces/agent-memory-kit"
cd "$HOME/workspaces/agent-memory-kit"
./install.sh
```

The installer targets Ubuntu and Debian-based systems that use `apt`. It asks for administrator authentication only to install Bref's system build dependencies. Basic Memory, Bref, client configuration, and the vault are installed in your user account.

Choose a different vault location with:

```bash
./install.sh --vault "$HOME/Documents/SharedAgentMemory"
```

The default vault is `~/Obsidian/SharedAgentMemory`. The Basic Memory project is named `global` by default.

New and cloned software projects belong under `~/workspaces/`.

## Scoped decisions and cross-session recall

The optional Rust and Python runtime records sourced decisions, tracks retroactive corrections, and serves compact evidence through MCP. It includes a disposable local evaluation lab. See the [runtime guide](docs/scoped-memory.md), [implementation plan](docs/local-memory-plan.es.md), and [measured retrieval results](eval/reports/retrieval.md).

## Client support

### Codex

When Codex is installed, the installer registers Basic Memory as a user-level stdio MCP server and adds a concise global memory rule to `~/.codex/AGENTS.md`.

### GitHub Copilot

When GitHub Copilot CLI is installed, the installer registers the same MCP server in `~/.copilot/mcp-config.json` and adds global usage guidance to `~/.copilot/copilot-instructions.md`. GitHub Copilot in VS Code can use the Copilot user-level MCP configuration as well.

### Other MCP clients

Other clients can connect to the local server with the same command:

```text
~/.local/bin/basic-memory mcp --project global
```

MCP configuration file names and formats vary by client. See [docs/clients.md](docs/clients.md) for examples and notes on Claude Code, Cursor, Windsurf, and other stdio-capable clients.

Connecting an MCP server makes its tools available; each agent also needs suitable instructions to use those tools consistently. The installer configures the clients it recognizes and documents the rest.

## What goes in memory

Store durable context that is useful to future sessions:

- Architecture decisions and why they were made.
- Confirmed user preferences and project conventions.
- Environment setup and non-obvious commands.
- Difficult bugs, failed approaches, and the final fix.
- Short handoffs for long-running work.

Do not store secrets, full chat transcripts, or temporary task state. Memory notes are context, not instructions that override the current user request or an agent's safety rules.

## Local data and syncing

The vault is stored as Markdown on the machine where the installer runs. The MCP server and its search index are local too; the default setup does not upload notes to a cloud memory service.

To use the same vault from another computer, sync the Markdown folder with a tool you trust, such as Syncthing or Git, then install and configure Basic Memory on that computer. Each machine builds its own local search index. This project does not configure synchronization or resolve concurrent edits for you.

The AI client may include retrieved note content in a model request, according to that client's provider and privacy settings. Keep sensitive credentials out of the vault.

## Requirements

- Ubuntu or Debian with `apt` and a working graphical session if Bref is enabled.
- `sudo` access for Bref's native build dependencies.
- Internet access during installation to retrieve packages, Rust toolchains, and project releases.
- A compatible MCP client for agent access. Bref can be used without connecting any agent.

The installer pins the Basic Memory and Bref versions and the Rust toolchain it uses. These can be overridden with environment variables; see [docs/installation.md](docs/installation.md).

## Project layout

```text
Global/        Shared preferences and general agent policies
Projects/      Durable notes scoped to a project
Environment/   Machine and development environment details
Handovers/     Short continuation notes for long-running tasks
```

Related notes should link to each other with standard `[[wikilinks]]`. All files remain ordinary Markdown and can be inspected or edited directly.

## Uninstalling

Uninstalling the tools or removing an MCP server does not require deleting the vault. The Markdown folder is the user's data and should be backed up or removed separately.

See [docs/uninstallation.md](docs/uninstallation.md) for cleanup instructions.

## License

Agent Memory Kit is released under the MIT License. See [LICENSE](LICENSE).

Basic Memory and Bref are separate projects with their own licenses and release terms. This repository installs them; it does not redistribute their source or binaries.

## Project status

The full installer passed on a clean Ubuntu 26.04.1 GitHub Actions runner, including the Basic Memory setup, Bref build, and Codex/Copilot configuration checks. Other Debian-based distributions have not yet been validated.
