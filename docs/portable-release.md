# Portable installation on Ubuntu x86_64

Use this package on Ubuntu 24.04 LTS x86_64 or a compatible newer Ubuntu system. Install Git, curl and CA certificates first. The archive contains the compiled scoped CLI, MCP server and helpers. Setup uses Basic Memory 1.1.0 and installs it with uv if missing. The first setup needs internet access. The optional Bref desktop application is available through the source installer.

## Install

Download the archive and its matching checksum from the same GitHub release. In the directory containing both downloads, run:

```bash
version=v0.1.0
archive="agent-memory-kit-$version-ubuntu-x86_64.tar.gz"
sha256sum -c "$archive.sha256"
tar -xzf "$archive"
"./${archive%.tar.gz}/install.sh"
export PATH="$HOME/.local/bin:$PATH"
```

The installer uses the current user's home directory, creates the shared vault at `~/Obsidian/SharedAgentMemory` and registers Basic Memory with detected Codex and Copilot clients. To use an existing vault elsewhere, pass `--vault /absolute/path`. Set `AGENT_MEMORY_PROJECT` to the corresponding existing Basic Memory project name. Install the clients separately and restart them after registration.

To use scoped memory, enter a Git repository, run `amk bind --project global`, then `amk doctor`. To generate scoped client profiles, run `amk client-profile /path/to/new/profile-directory`. Use its `codex` directory as `CODEX_HOME` and its `copilot` directory as `COPILOT_HOME`.

## Upgrade and roll back

Download and verify the next release, extract into a new directory and run its installer as the same user with the same project and vault. Each package installs its runtime into a versioned directory. The launcher switches after setup completes. A repeated installation of the same version preserves the previous rollback target.

To restore the runtime active before the latest upgrade, run `./install.sh --rollback` from the extracted portable package. Re-run the desired version's installer to activate it again. A compatible source installation using the kit's managed runtime symlink can also serve as the rollback target. Rollback switches the executable used by new processes. Restart your clients to use it. The vault, client configuration and Basic Memory installation have their own lifecycle. Back up the vault separately when transferring memory to another machine.
