# Agent Memory Kit

[Install the prebuilt Ubuntu x86_64 release, upgrade or roll back](docs/portable-release.md) · [Download releases](https://github.com/ramongranda/agent-memory-kit/releases)
**A local-first, shared Markdown memory vault for coding agents.** Connect Codex, GitHub Copilot, and other MCP-compatible clients to one knowledge base, then browse the same notes in Bref or any Markdown editor.

The Ubuntu installer sets up a shared vault and client connections. An optional Rust runtime adds scoped search, decision history, source checks and human-reviewed sharing across repositories.

[Agent skills](docs/skills.md) · Nine scoped workflows, optional SkyVektor integration and a shared installer for four clients.

Transfer an existing vault with `amk backup FILE`, preview it on the new machine with `amk restore FILE`, then use `--apply` to restore and reindex. [Backup contents and conflict handling](docs/portable-release.md#transfer-memory-to-a-different-checkout).

## Agent ecosystem

Agent is a family of tools for coding agents. Choose the components that fit your workflow.

| Project | Role |
| --- | --- |
| [Agent Memory Kit](https://github.com/ramongranda/agent-memory-kit) **(this repository)** | Share scoped Markdown memory across coding agents and manage local credentials. |
| [SkyVektor](https://github.com/ramongranda/skyvektor) | Test desktop workflows in a simulator and compare scripted runs. |
| [Agent Memory Studio](https://github.com/ramongranda/agent-memory-studio) | Monitor Agent activity on the web, Windows, Linux and macOS. Pair Android or iOS for live reports and individual reviews. |
| [Agent DevOps Kit](https://github.com/ramongranda/agent-devops-kit) | Connect agents to Jenkins, Jira, Confluence, GitHub Actions and SonarQube through MCP. |
| [Agent Model Router](https://github.com/ramongranda/agent-model-router) | Zero-config Rust local model router with auto-discovery and 16-task evaluation across connected providers. |

AMK uses [Basic Memory](https://github.com/basicmachines-co/basic-memory) for the shared vault. [Bref](https://github.com/alarboulletmarin/bref) can browse the same Markdown files. The panel and native readers now live in Studio. Install them separately if you want to explore reports.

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

The optional Rust runtime records sourced decisions, tracks retroactive corrections, and serves compact evidence through MCP. When a brief flags competing decisions, agents can use `amk compare` or the MCP tool `amk_compare` to read both versions and cite their sources. An explicit `resolve-conflict` operation supersedes the reviewed alternatives and preserves their history. It includes a disposable local evaluation lab. See the [runtime guide](docs/scoped-memory.md), [implementation plan](docs/local-memory-plan.es.md), and [validation results](eval/reports/validation.md).

### MCP session lifetime and timeouts

Before each memory operation, `amk mcp` reloads the repository profile. A validation error keeps a healthy Basic Memory process running. A changed profile or disconnected backend requires a new session. A missing or invalid profile blocks the operation. AMK does not automatically replay a failed request. If a write times out, check its result before retrying.

Basic Memory project listing, initialization and tool discovery each have a 30-second limit. Each backend tool call has a 60-second limit and shutdown allows 5 seconds. These limits apply to individual steps, so a multi-step operation can take longer. MCP pilot commands and credential status checks have 30 seconds each. The opt-in hosted handoff has 30 minutes for the full exchange. On timeout, AMK stops the helper process group.

## Reusable credentials on Ubuntu

The installed `amk mcp` server uses the Rust MCP SDK over stdio. Repository binding, Codex and Copilot profile generation, tool discovery, pilot operations and credential enrollment status run in Rust. Binding looks up the configured vault through the Basic Memory CLI. The Rust `amk doctor` client verifies the local vault mapping and exercises search through Basic Memory’s stdio MCP interface. Recording, conflict resolution, review and comparison use the Rust client directly. The MCP server reuses its Basic Memory connection. Both the CLI and MCP run scoped brief retrieval in Rust, including Markdown passages, wikilinks, historical revisions, changed-file anchors and byte budgets. Expanding cited passages and revisions also runs in Rust and rechecks the supplied checksum. The same Rust client handles workflow discovery, recipe review, timeline pagination and regression checks. Basic Memory is an external Python service. The evaluation harness runs in Rust. The optional trace and historical benchmarks build a Rust extension on demand. It runs inside Basic Memory’s interpreter to time internal search phases or call the original runtime from its pinned Git revision. The hosted handoff tool is available only in profiles launched with `--allow-hosted-handoff`.

Install the optional runtime with `./install.sh --with-amk`. If Basic Memory is already installed in its uv tool environment, run `scripts/install-runtime.sh` from the checkout. The build requires Cargo and Rust 1.89 or later. For credentials, the desktop session must provide a persistent default Secret Service collection, such as a GNOME login keyring protected by a password. Install the Codex and Copilot CLIs before installing the runtime to capture their executable directories. Rerun the runtime installer if either CLI moves.

[AMK Vault](crates/amk-vault/README.md) provides native credential storage for trusted Rust clients on Linux, Windows and macOS. Agent DevOps Kit scopes each service credential by profile, service, endpoint and account. The portable library does not make the entire AMK runtime available on Windows or macOS.

The Ubuntu credential broker uses AMK Vault with the open-source `secret-service` crate. It stores two dedicated lab credentials in the desktop keyring and can use them for one named operation, `hosted-handoff`. The shared Markdown vault contains project knowledge. The keyring contains the credentials. The CLI exposes enrollment, status, removal and the approved operation. It has no command to print a token or to run an arbitrary program with one. [Rust library](https://github.com/open-source-cooperative/secret-service-rs) · [Secret Service specification](https://specifications.freedesktop.org/secret-service/latest/description.html)

### Enroll once and use from later sessions

Run these commands in your own desktop terminal. The enrollment prompts hide input. Enter a dedicated OpenAI API key for `openai` and a GitHub token authorized for Copilot CLI for `copilot`. A fine-grained GitHub token needs the **Copilot Requests** permission. [Copilot CLI authentication](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference)

```bash
amk credentials enroll openai
amk credentials enroll copilot
amk credentials status
amk credentials run hosted-handoff
```

The broker retrieves the two entries from the unlocked keyring and passes them through a private pipe to the installed handoff runner. The runner authenticates each CLI in a disposable profile. It writes a random decision with one client and requires the other client to recover it through MCP. A successful live run prints both lines below and uses the associated provider accounts.

```text
pass: codex to copilot
pass: copilot to codex
```

| Situation | What to do |
|---|---|
| A provider shows `missing` | Run `amk credentials enroll openai` or `amk credentials enroll copilot` in your terminal. |
| The keyring is locked or unavailable | Unlock the login keyring in the desktop session and check `amk credentials status` again. |
| A token has expired or needs rotation | Issue a replacement at the provider, then run `enroll` again for that provider. |
| You want to remove access | Run `amk credentials forget openai` or `amk credentials forget copilot` and confirm. To invalidate the token elsewhere, revoke it at its provider as well. |
| You need access after losing or replacing a machine | Restore a tested, encrypted backup of the desktop keyring with its unlock credentials, or issue new provider credentials and enroll them on the new machine. A vault backup contains only the Markdown memory. |

Keep secrets out of chat, Git, notes and shell arguments. The broker limits what its interface returns. Other programs running as your desktop user remain subject to the desktop keyring's own access controls. Use separate OS accounts or equivalent isolation for mutually untrusted agents. Enrollment labels appear as **Agent Memory Kit · openai lab** and **Agent Memory Kit · copilot lab** in the desktop keyring manager.

### What an agent can request

A client connected to the scoped AMK server can call `amk_request_access` with `{"operation":"hosted-handoff"}`. It receives a readiness status or enrollment instructions. A shell-capable agent can invoke the fixed CLI operation. To give an MCP-only client the execution tool as well, generate an explicitly enabled profile in a new directory from a bound repository.

```bash
amk client-profile --allow-hosted-handoff "$HOME/.config/amk-handoff-clients"
env CODEX_HOME="$HOME/.config/amk-handoff-clients/codex" codex
# Or launch Copilot in its own profile.
env COPILOT_HOME="$HOME/.config/amk-handoff-clients/copilot" copilot
```

These profiles register `amk_run_hosted_handoff`. Default scoped profiles expose only the access check for this capability. Direct Basic Memory profiles continue to serve the vault. Each client that needs broker tools must connect to the AMK server.

### Can I sign in through the browser?

Yes, for interactive client sessions. Run `codex login` or `copilot login --web-flow`, choose the intended account in the provider's page and approve the request. The client receives the authorization from its provider. The kit does not read browser cookies, saved passwords or browser profiles. Codex also supports ChatGPT sign-in, and Copilot CLI supports device-code login for remote terminals. Check the client's credential-store settings on the target machine. GitHub documents a plaintext fallback when a system credential store is unavailable. [Codex authentication](https://developers.openai.com/codex/auth/) · [Copilot CLI login](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference)

### Repeat the handoff with browser-authenticated clients

Once both dedicated pilot profiles are signed in, run:

```bash
amk web-handoff
```

On a new workstation, first generate the profile pair from a bound repository and sign in once through each provider. The default profile directory is shown below. If you already have this pair, reuse it.

```bash
pilot="$HOME/.config/agent-memory-kit/field-trial-with-handoff"
amk client-profile "$pilot"
env CODEX_HOME="$pilot/codex" codex login
env COPILOT_HOME="$pilot/copilot" copilot login --web-flow
amk web-handoff
```

For another dedicated pair, run `amk web-handoff --profiles /absolute/path/to/pair`. The command retains the native authentication in each client. It creates a disposable repository and vault and grants the lab server's read and record tools for this invocation. Each client writes one random decision. The verifier traces the MCP tool names and checks the value actually returned by the other client. A successful run prints `pass: codex to copilot` and `pass: copilot to codex`. The installed command passed in both directions on the pilot workstation. Browser approval and provider access are needed again if a native session expires.

For the independent broker-backed handoff, enroll the two dedicated credentials as described above. For a one-time key-based run, `cargo run --locked -p amk --bin amk-handoff -- --prompt` accepts them privately.

### Evaluate cross-client corrections after restore

From a source installation with Rust and authenticated pilot profiles, run the paired evaluation with an explicit model ID supported by each account:

```bash
amk correction-eval "$CODEX_MODEL" "$COPILOT_MODEL" > correction-results.jsonl
```

For a Copilot model available only through default routing, pass `default:MODEL_ID`; the harness checks the effective model in each call’s usage report. Pass `--profiles DIR` after the model IDs to select a different profile pair. Each direction runs three trials. The reader first gets an empty vault. Then the writer records a random packet prefix and corrects it through MCP. The harness takes a snapshot after each write, restores each into a separate project, and gives the same reader model the same task in a fresh session from the same Git commit. Each reader returns a Rust constant declaration. The harness applies it to the checkout, compiles the encoder, and classifies the emitted packet bytes as previous, corrected or other. Invalid responses, compilation failures and runtime failures have separate outcomes.

Each JSONL row reports the models, fixture commit, functional result, traced lookup and elapsed reader time for each condition. The baseline runs before the expected value exists. Its score is reported independently. Acceptance requires a traced lookup in all three conditions. In each of the six trials the previous snapshot must produce the previous prefix and the corrected snapshot must produce the corrected prefix. Setup or provider errors stop the run and preserve completed rows. Hosted calls use the selected accounts. The default `amk web-handoff` remains the shorter connectivity test.

## Field pilot and search diagnostics

To observe one repository for seven days, bind the repository to the scoped runtime and use the installed CLI. From within that repository you can omit `--repo`. Record outcomes only after a genuine task provides evidence for them.

```bash
amk --repo "$HOME/workspaces/example" pilot start
amk --repo "$HOME/workspaces/example" pilot status
amk --repo "$HOME/workspaces/example" pilot log reused "$(cat /proc/sys/kernel/random/uuid)"
```

For a verified cross-client reuse, run `log reused UUID --writer codex --reader copilot` with the original event UUID on retries. Each optional flag accepts `codex`, `copilot` or `other`. The per-period `reuse_directions` report includes same-client reuse. A missing endpoint is `unknown`; entries missing both, including historical observations, are `unattributed`. Only client categories are stored.

After starting a pilot from the CLI, agents connected to the scoped MCP server can call `amk_pilot_status()` for the latest report or pass `period` for a historical report. To record verified reuse by Copilot of a decision written by Codex, call `amk_pilot_log` with `outcome="reused"`, a fresh `event_id` UUID, `writer="codex"` and `reader="copilot"`. For a verified lookup miss, use `outcome="no-match"` and optionally supply `empty_reason`. Both tools use the bound repository’s CLI journal. A retry through either interface with the same UUID and details returns the report for the original period, even after a later period starts. The observation counts once. Reusing the UUID with different details returns an error. Both return `{"status":"not-started"}` if the pilot has never been started.

When queuing an observation, keep the period number returned by `status` alongside its UUID. Pass that number to `log --expected-period N` or to `amk_pilot_log` as `expected_period`. A delayed first delivery for a previous period then returns an error. A retry of an existing UUID succeeds when its stored period and details match.

Use `amk pilot history` or `amk_pilot_history()` to list periods newest first with their dates, status, finalization and observation count. The default page contains up to 12 periods. Choose a limit from 1 to 100 and pass the returned `next_before` as `--before` (MCP: `before`) to read older periods. A null cursor marks the final page. Use `status --period N` for the detailed report.

The four outcomes are `reused` for a verified decision that helped, `repeated-correction` when a user had to repeat a recorded correction, `obsolete` for an outdated answer actually delivered, and `no-match` for a lookup without evidence. For an empty brief, use `log no-match UUID --empty-reason budget`, substituting the returned `scope_empty`, `no_match` or `budget` category. The per-period `empty_reasons` counts sum to the `no-match` total; older events and entries without a reason count as `unknown`. Retry with the same UUID and category. The log stores an event UUID, timestamp, outcome and optional category in repo-specific local state under `$XDG_STATE_HOME/agent-memory-kit/field-pilots/` (default `~/.local/state/`). Reuse the UUID when retrying the same observation. The seven-day window ends even if the machine is offline. When `status` is `closed` and `finalized` is `false`, run `amk pilot close` to archive the report. A successful close returns `finalized: true`, which also appears in subsequent CLI and MCP status reports for that period. The report includes `activity_days`, the number of distinct UTC calendar days with recorded observations. After `close`, run `next` to open another seven-day period for the same repository. Use `status --period 1` to read the first report, or plain `status` for the latest period. Each report includes its period number. The database retains every period; `report.json` contains the most recently closed report. Existing journals become period 1 automatically. Run `close` once with the updated script before opening a successor to a previously closed legacy period. Zero observations mean there was no recorded evidence.

The synthetic evaluations are separate from field observations. A 10,000-note baseline returned all 300 expected results, but empty searches had a p95 of 4.42 seconds. On the same seeded corpus, the optimized run retained 300/300 correct results. Empty-result p95 fell to 14.4 ms and overall p95 to 235.4 ms. Answerable p95 rose from 113.7 to 255.1 ms in the separate runs. The kit can now skip text search when the authorized scope is empty or a bounded local check rules out managed history for a historical query. Ordinary current searches in populated scopes and hybrid searches keep their backend path. Run the internal trace on the synthetic corpus with the command below. It times the scoped search request and the extra index-readiness check after an empty result. [Validation reports](eval/reports/validation.md)

```bash
cargo build --locked
mkdir -p out
cargo run --locked -p amk --example lab -- heldout --notes 10000 --profile --backend-trace --out out/trace.json
```

A follow-up ran both revisions on the same open index and alternated their execution order. On 250 answerable queries, p95 was 135.1 ms for the baseline and 124.6 ms for the current runtime. The family-bootstrap interval for the difference crossed zero. On 50 empty queries it fell from 4,390.4 to 10.3 ms. Both versions returned identical packets on all 300 cases. [Paired measurement and field observation](eval/reports/validation.md#same-index-latency-and-field-observation)

The isolated credential test uses two private D-Bus sessions and a throwaway GNOME keyring. Run `cargo build --locked -p amk-credentials && cargo run --locked -p amk --example keyring` on a machine with `dbus-run-session` and `gnome-keyring-daemon`. It verifies rotation, persistence across a service restart and delivery through the private pipe using synthetic credentials. A broker-backed hosted handoff requires successful enrollment. The browser-backed command uses the two authenticated client profiles. [Measured search and broker results](eval/reports/validation.md#scoped-negative-search-shortcut)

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
