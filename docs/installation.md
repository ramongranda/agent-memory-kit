# Installation details

## Supported systems

The installer targets Ubuntu and Debian-based distributions with `apt`. Bref's native build dependencies are installed through `sudo apt-get`; the memory tools, generated client configuration, and vault remain in the current user's home directory.

The full installer has passed on a clean Ubuntu 26.04.1 GitHub Actions runner, including the Bref build and simulated Codex/Copilot configuration checks. Other Debian-based distributions have not yet been validated.

## Install

```bash
git clone https://github.com/ramongranda/agent-memory-kit.git "$HOME/workspaces/agent-memory-kit"
cd "$HOME/workspaces/agent-memory-kit"
./install.sh
```

The script installs Basic Memory if it is missing, creates the `global` project and standard vault folders, configures detected Codex and GitHub Copilot clients, and builds Bref. To configure only the memory backend and clients, use `./install.sh --without-bref`.

Set a custom vault path with `--vault`:

```bash
./install.sh --vault "$HOME/Documents/SharedAgentMemory"
```

The script will not silently move an existing Basic Memory project that uses the requested project name but points to another directory. Choose another project name with `AGENT_MEMORY_PROJECT` or move that project deliberately before retrying.

## Pins and overrides

Defaults are pinned so another Ubuntu install uses a predictable combination:

| Component | Default |
| --- | --- |
| Basic Memory | `1.1.0` |
| Bref | `v0.4.9` |
| Rust toolchain for Bref | `nightly-2026-12-29` |
| Basic Memory project | `global` |
| Vault directory | `~/Obsidian/SharedAgentMemory` |

Override pins or paths with environment variables:

```bash
BASIC_MEMORY_VERSION=1.1.0 \
BREF_REF=v0.4.9 \
RUST_TOOLCHAIN=nightly-2026-12-29 \
AGENT_MEMORY_PROJECT=global \
./install.sh
```

`BREF_REF` should name a Bref git tag. `AGENT_MEMORY_INSTALL_ROOT` changes Bref's user-level installation directory. `AGENT_MEMORY_VAULT` changes the default vault path; `--vault` takes precedence.

## What the installer changes
The installer builds the Rust client-configuration helper with Cargo. If Cargo is missing, it bootstraps the stable toolchain through rustup. Set `AMK_SETUP_BIN` to an existing trusted `amk-setup` executable to skip this build.

- Installs Bref's apt build prerequisites when Bref is enabled.
- Installs Basic Memory with `uv` only if no `basic-memory` command is already available.
- Creates the vault folders and adds a generic policy note if one does not exist.
- Registers the same `basic-memory mcp --project global` server with Codex and Copilot when those clients are detected.
- Merges a marked memory-instructions block into the detected client's global instructions. Existing instruction files are backed up once and unrelated text is preserved.
- Installs Bref, a user-level launcher, its desktop entry, and icon. An existing Bref config that points to another vault is left alone.

Existing MCP entries named `basic-memory` are left untouched by the Codex setup. If that entry points to another command or project, inspect it before using it with this vault. Copilot's existing entry is left untouched when it differs from the requested command.

## Build dependencies for Bref

The installer requests these packages:

```text
build-essential ca-certificates curl fonts-noto-color-emoji git
libfontconfig-dev libfreetype-dev libvulkan-dev libwayland-dev
libxcb-xkb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev pkg-config
```

Bref is built from its tagged source with a pinned Rust nightly because the selected release uses syntax that the stable toolchain in the original setup rejected.
