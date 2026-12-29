# Uninstallation

Agent Memory Kit keeps your vault separate from its tools. Do not remove the vault unless you intend to delete its Markdown notes.

## Disconnect clients

Only remove the MCP entry if it points to this Basic Memory project and you no longer want that client to use it:

```bash
codex mcp remove basic-memory
copilot mcp remove basic-memory
```

Other clients have their own MCP removal steps. Remove the managed instruction block from the relevant instruction file if you no longer want the memory behavior there. Existing user instruction text is outside the managed block.

## Remove Bref

```bash
rm -rf "$HOME/.local/opt/agent-memory-kit/bref"
rm -f "$HOME/.local/bin/bref"
rm -f "${XDG_DATA_HOME:-$HOME/.local/share}/applications/dev.andrea.Bref.desktop"
rm -f "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/dev.andrea.Bref.svg"
```

This does not remove Rust, system packages, Basic Memory, or the vault. Remove those separately only if they are no longer used elsewhere.

## Remove Basic Memory

If the installer added Basic Memory and no other agent or project uses it, remove the uv tool with:

```bash
uv tool uninstall basic-memory
```

The installer leaves an already available Basic Memory installation in place, so check before uninstalling it.

## Keep or remove the vault

The default vault is `~/Obsidian/SharedAgentMemory`. Back it up before moving or deleting it. Uninstalling the agent clients does not require the vault to remain at that path.
