# Portable installation on Ubuntu x86_64

Use this package on Ubuntu 24.04 LTS x86_64 or a compatible newer Ubuntu system. Install Git, curl and CA certificates first. The archive contains the compiled scoped CLI, MCP server and helpers. Setup uses Basic Memory 1.1.0 and installs it with uv if missing. The first setup needs internet access. The optional Bref desktop application is available through the source installer.

## Install

Download the archive and its matching checksum from the same GitHub release. In the directory containing both downloads, run:

```bash
version=v0.2.0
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

To restore the runtime active before the latest upgrade, run `./install.sh --rollback` from the extracted portable package. Re-run the desired version's installer to activate it again. A compatible source installation using the kit's managed runtime symlink can also serve as the rollback target. Rollback switches the executable used by new processes. Restart your clients to use it. The vault, client configuration and Basic Memory installation have their own lifecycle. Use the transfer commands below to move memory to another machine.

## Transfer memory to a different checkout

From the bound source checkout, run `amk backup "$HOME/project.amkb"`. Copy the resulting file to the other machine over a private channel. The archive is private to the creating user and contains plaintext. Its SHA-256 checksum detects changes and corruption. Verify the file's origin separately.

On the destination, install the kit and register a local Basic Memory project. From the new Git checkout run:

```bash
amk restore "$HOME/project.amkb"
amk restore "$HOME/project.amkb" --apply
amk doctor
```

For a transfer to a differently named project, you can register an empty destination vault before the preview:

```bash
mkdir "$HOME/Obsidian/RecoveredMemory"
basic-memory project add recovered "$HOME/Obsidian/RecoveredMemory" --local
amk restore "$HOME/project.amkb" --project recovered
```

Use the same project name for apply. The installer seeds its own vault with `Global/Agent Memory Policy.md`. Its project-specific permalink can cause a conflict if you restore into that vault under a different project name.

The first command verifies the archive and previews additions, identical files, suppressed notes and conflicts without changing the vault or binding the checkout. Use `--project NAME` on both restore commands to select a different local project. An unbound checkout receives the original scope UUID and default retrieval settings. An existing binding must already match the destination project, vault and scope. Explicit shared-note permissions and local retrieval settings belong to each machine.

A snapshot includes **all visible Markdown notes in the bound Basic Memory vault**, the source checkout's scope UUID, published evidence manifests and the user's opaque AMK deletion markers. It omits symlinks, hidden paths, attachments, drafts, credentials stores, agent profiles and search databases. A recognized credential pattern in a note blocks backup and identifies the file. Review notes for private information before transferring the archive. Keep external editors and direct Basic Memory writers idle during a transfer.

Restore merges missing files and preserves identical ones. It refuses to overwrite different content or merge a deletion marker with a still-present forgotten note. Move the conflicting files outside the vault and repeat the preview. Existing deletion markers take precedence over older backups. Apply rebuilds the destination search index. After an interrupted apply, retry the same command to finish. Back up into a new filename each time.
