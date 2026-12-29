# Scoped local memory

The optional `amk` CLI and MCP server use the Rust MCP client to access Basic Memory 1.1.0 and resolve decisions in Rust. One server process serves each client and keeps its backend connection open. Markdown holds the evidence. Open the same files in Bref to inspect revisions and sources.

## Install and bind

Install the stable Rust toolchain with Cargo first. Basic Memory runs as a separate stdio service. The installed AMK executables are native binaries.

```bash
./install.sh --with-amk
cd ~/workspaces/example
amk bind --project global
amk doctor
amk inventory
```

With Basic Memory already installed, `scripts/install-runtime.sh` installs just the optional component. `bind` creates a new UUID and a private local profile for the Git common directory. Worktrees share the UUID. To reconnect an existing vault on another machine, pass its original UUID using `--scope UUID`. `--share 'Global/Shared Agent Memory Preferences.md'` allows that specific existing note. Add each shared note explicitly. Pass `--mode hybrid` when local FastEmbed weights are available. The default textual search works offline. `--graph` enables exploration of Markdown wikilinks. Relative file anchors refer to the current worktree.

## Choose a client profile

Generate client files into a new directory. The command displays the resulting paths.

```bash
amk client-profile "$HOME/.config/amk-example-clients"
env CODEX_HOME="$HOME/.config/amk-example-clients/codex" codex
env COPILOT_HOME="$HOME/.config/amk-example-clients/copilot" copilot
```

Authenticate within a selected client if required. Each profile registers one stdio endpoint using an absolute launcher and checkout path. To return to the original client setup, launch the client normally. Access through the original Basic Memory server or the filesystem remains governed by those tools. These profiles scope retrieval and do not isolate mutually untrusted operating system users.

## Record, retrieve, revise and forget

The CLI reads JSON on stdin. The operation UUID identifies one write and must be reused for a retry. The write returns a checksum. The following fixture can be used in a disposable project.

```bash
amk record <<'JSON'
{"key":"export-header","text":"Use X-Atlas-Compat in the legacy exporter.","reason":"The older consumer requires this spelling.","source":"decision:atlas-02","op":"c34ab84e-d495-4c64-a30e-f86d1194ecd1","files":["src/export.rs"]}
JSON
echo '{"task":"export-header","files":["src/export.rs"]}' | amk brief
echo '{"key":"export-header"}' | amk review
amk regressions
```

Use `amk regressions --key export-format` or call the read-only MCP tool `amk_regressions` with `{"key":"export-format"}` to check one decision. Omit the key to check the bound repository. A missing decision returns `empty`; an existing decision with no corrections returns `pass` with zero checks. The `failures` list retains the revision IDs. Each `failure_details` entry includes the key, responsible revision, reason, and the IDs missing from or unexpected in the active set.

When a CLI or MCP brief returns `status: empty`, inspect `empty_reason`. `scope_empty` means there are no visible note paths. `no_match` means no eligible evidence was found for this query and its time filters. `budget` means at least one eligible item was found but none fit the response. Retry with a larger budget if below the 1,200-byte maximum. An individual item can exceed that maximum. The `degraded` field still reports search or source limitations.

For explicit resolutions, `amk regressions` compares the active revisions immediately before and after the write at its effective date and original knowledge cutoff. A partial resolution passes when the replacement and all unreviewed alternatives remain active. New resolutions also record the reviewed IDs separately from the supersession links. For older resolutions the links are the only surviving record of which alternatives were reviewed.

Use a new UUID and the last checksum in `base` for a correction. For a retroactive change, specify `effective` with an ISO timestamp and timezone. Read a historical decision with independent `valid_at` and `known_at`. An outdated base produces `conflict`. Even with the current checksum, an ordinary correction to a key with competing active revisions returns `conflict`, the revision IDs and the checksum. The history stays intact for comparison and explicit resolution. An ordinary correction checks both the current instant and its effective date against the history known at write time. It replaces only the revision applicable on its effective date. If another revision is already scheduled, the correction ends at that next start (or earlier if its handoff expires). Previously stored revisions keep their original intervals. On a conflict, CLI and MCP briefs retain the `conflicts` list of decision keys. When the byte budget permits, `conflict_details` maps each reported key to a reason: `changed_files` lists the affected repository-relative paths in `files`, and `competing_revisions` lists the applicable revision IDs in `revisions`. Review the files or compare the revisions before reusing the decision. A small budget can omit a whole detail entry; retry a focused query with the default budget. A handoff expires after 14 days. The compact response is limited using UTF-8 bytes as a conservative context budget. It can contain fewer than five passages. Native decisions support expansion by key, revision and checksum. Older Markdown notes return a passage and reference for expansion.

Use `amk timeline` or the read-only MCP tool `amk_timeline` to discover changes without guessing their dates. Supply the decision key and a half-open interval with timezone-aware timestamps. Optional `known_at` reconstructs what the agent could have known at a particular instant (default: query time).

```bash
printf '%s\n' '{"key":"export-format","start":"2027-01-01T00:00:00Z","end":"2027-02-01T00:00:00Z"}' | amk timeline
```

For long histories, add `"limit":10` to return at most ten complete segments. Repeat the same key, start and end and pass the returned `next_cursor` object as `cursor`. The cursor carries the page size, knowledge cutoff and note checksum. Stop when `next_cursor` is null. A changed or removed note yields `stale`; restart the query to read the new snapshot. Omitting both pagination arguments returns the original full response.

The segments cover the entire interval, including gaps after expiry. Each has an inclusive `start`, exclusive `end`, and a status: `ok` includes the revision ID, text and source; `conflict` lists the competing IDs; `empty` means no applicable revision. Use the returned key and checksum for follow-up comparisons. The timeline describes recorded validity; use a brief to check current file anchors before applying a decision.

To compare competing revisions, copy the key, two IDs and the checksum from the same brief. Both CLI and MCP return the revisions in request order, including their text, reason, source, recording time and validity interval. A null `valid_to` means the revision has no scheduled end. A successful comparison reads historical evidence without choosing a winner. If the note changes, request a new brief before comparing again.

```bash
printf '%s\n' '{"key":"export-format","revisions":["<first-id>","<second-id>"],"checksum":"<brief-checksum>"}' | amk compare
```

Codex and Copilot can send the same arguments to `amk_compare`.

To record an explicit resolution, pass the comparison checksum, the IDs you reviewed, a new operation UUID and a sourced decision to `amk resolve-conflict` or `amk_resolve_conflict`. For example:

```bash
printf '%s\n' '{"key":"export-format","revisions":["<first-id>","<second-id>"],"checksum":"<comparison-checksum>","text":"Use CSV for billing exports.","reason":"The billing importer requires CSV.","source":"docs/billing.md","op":"<operation-uuid>","files":["docs/billing.md"]}' | amk resolve-conflict
```

The command appends a decision effective now by default. To schedule it, supply an ISO timestamp with timezone in `effective`. Query the brief with `valid_at` set to that instant, compare the cited IDs, and pass their checksum. The resolution takes effect at that instant and ends when the next known revision starts. Earlier queries and subsequent scheduled decisions retain their history. It replaces only the named revisions competing at the effective instant. Supply `files` if the new decision depends on repository files. Retry an identical operation with its original UUID. On `stale`, obtain a fresh brief and review the current alternatives. After `updated`, run the brief for the same effective instant to check whether a third alternative still requires review.

Use `amk forget` with the key and checksum for a preview, then include `"apply":true` to remove that key's history. A local marker prevents retries from restoring it. Keep the profile state directory when restoring a vault. Copies kept outside this kit, independent client histories and backups need their own retention policy.

## Review a recipe

`amk propose` takes a recipe name, two to five decision keys and a counterexample. Both decisions must have current, distinct source identifiers. `amk recipe` takes the name and recomputes the supporting evidence. Changed, missing or expired evidence makes the recipe stale. Source identifiers describe provenance supplied by the author. A reviewer's judgment is needed to establish that they actually refer to independent evidence.

## Reproduce the evaluations

```bash
cargo build --locked
cargo test --locked -p amk --test temporal
cargo run --locked -p amk --example lab -- runtime
cargo run --locked -p amk --example lab -- registration
cargo run --locked -p amk --example retrieval -- replay --mode hybrid --weights "$HOME/.basic-memory/fastembed_cache" --variant B --out out/B
cargo run --locked -p amk --example retrieval -- replay --mode hybrid --weights "$HOME/.basic-memory/fastembed_cache" --variant C --out out/C
cargo run --locked -p amk --example retrieval -- score --baseline out/B --candidate out/C --report out/report.md
```

The retrieval fixture uses temporary storage and copies provisioned model weights. Corpus seed, model, mode, evidence and individual timings are stored in the output directory. Review the [retrieval comparison](../eval/reports/retrieval.md) and [multilingual comparison](../eval/reports/multilingual.md). These measure returned evidence. The temporal, recipe and MCP checks use separate cases. Model-generated coding success and long-term reduction of repeated mistakes need independent measurements.

## Removal

Launch the clients with their previous profiles. The optional components are the generated profile directory, the `~/.local/bin/amk` launcher and `runtime/` under the installer root. Their removal leaves Basic Memory notes intact. Bindings and deletion markers live under `$XDG_CONFIG_HOME/agent-memory-kit/` or `~/.config/agent-memory-kit/`. Keep markers together with the corresponding vault backup.

## Scope and timeline load test

Build the debug resolver with `cargo build --locked`. Run the Rust benchmark from the checkout with Basic Memory on PATH. The optional internal trace and historical comparison build the Rust extension `amk_eval_bridge` with Cargo and load it into the interpreter supplied by Basic Memory. The trace uses CPython’s monitoring API to time coroutine calls across suspension and resumption. The historical comparison executes the original source from Git.

```bash
cargo run --locked -p amk --example lab -- heldout --notes 1000 --out /tmp/heldout.json
```

The seeded fixture assigns unrelated identifiers to independent repositories. It queries four worlds per group, including an empty world and a retroactive change viewed at three different points in time. The verifier checks the exact answer or abstention. The groups share one task template. Peak child RSS includes indexing, and query percentiles include the first query after opening the connection. Recorded measurements are in [the reports directory](../eval/reports/).

A forget preview reports the number of dependent recipes. Applying it removes those recipe manifests and the source. A retry can finish an interrupted deletion with the original source checksum. Copies exported to other systems have their own retention policies.

The [verified edit comparison](../eval/reports/task-edits.md) uses the same retrieval packets to generate and verify disposable JSON configuration edits. Reproduce it after the paired retrieval commands with `cargo run --locked -p amk --example retrieval -- tasks --baseline out/B --candidate out/C --report out/task-edits.md`.

Use `amk inspect` for a Markdown table of current, conflicting, stale and invalid sources. The report goes to standard output. Configure a new binding with `--handoff-days N` to change the 14-day default. With `--graph --graph-hops 2` a compound query can traverse a second explicit wikilink within the allowed scope. Short links with ambiguous targets are skipped.

## Review a generalization for sharing

A human can publish a short generalization supported by two independent, current decisions from different bound repositories in the same project and vault. The first implementation accepts single-revision decisions without file anchors or expiration. In the first repository, provide the second checkout and one source key from each repository.

```bash
amk stage-global <<'JSON'
{"other_repo":"/home/user/workspaces/second","keys":["first-decision","second-decision"],"slug":"compiler-guide","summary":"Rebuild the compiler cache after upgrading the toolchain."}
JSON
amk publish-global DRAFT_UUID
```

The draft stays under the user's private state directory. Pending drafts expire after 24 hours and are cleaned up on the next draft operation. The publication command previews the exact destination and text in an interactive terminal. Check the wording for private project names or values before confirming. The published Markdown contains only the reviewed title and summary. The managed profile requires an explicit `--share Global/Reviewed/compiler-guide.md` allowlist entry and a matching local provenance manifest. Changing either source invalidates the shared item. Forgetting a source removes the dependent publication. After a move to a new vault path, the managed profile requires a fresh review for published items. A direct Markdown reader can see any files to which its operating-system account has access.

## Restore an offline text profile

For a real transfer, use the installed `amk backup` and `amk restore` commands. [Transfer a vault and its deletion markers](portable-release.md#transfer-memory-to-a-different-checkout).

For a synthetic transfer, run `cargo run --locked -p amk --example lab -- seed /tmp/amk-fixture` on the source machine. Copy that generated fixture directory and run `cargo run --locked -p amk --example lab -- restore /tmp/amk-fixture` on the target with the runtime installed. The fixture deliberately includes an old snapshot of a forgotten note. The check verifies the current decision and the continued suppression of that snapshot after rebuilding search. For an offline restoration, register the empty destination project first, copy the Markdown and deletion markers, then run `basic-memory reindex --search --project PROJECT`. Bind the new checkout using the original scope UUID.

Current queries include changed worktree paths, including both names of a detected Git rename. Historical queries use only explicitly supplied file paths. Use `--ignore-worktree` when binding to disable automatic path collection. File contents stay out of the retrieval query.

## Hosted handoff evaluation

`amk web-handoff` reuses browser-authenticated Codex and Copilot pilot profiles with disposable MCP data. Use `--profiles DIRECTORY` to select the parent of a different dedicated profile pair. See the [browser setup and pass criteria](../README.md#repeat-the-handoff-with-browser-authenticated-clients).

`cargo run --locked -p amk --bin amk-handoff --` runs Codex → Copilot and Copilot → Codex in separate clean profiles using two random synthetic decisions. It checks the stored record, the reader's answer and the MCP tool names actually invoked. To enable it, supply dedicated lab credentials through `AMK_LAB_CODEX_API_KEY` and `AMK_LAB_COPILOT_TOKEN`. Alternatively, run `cargo run --locked -p amk --bin amk-handoff -- --prompt` in your own interactive terminal and enter the two credentials at the hidden prompts. Without credentials the result is `not_run`. The two independent stdio client tests and CLI registration checks can run locally without hosted credentials.

## Repository maintenance pilot and query profiling

Run the following from the kit checkout with the debug resolver built and Basic Memory installed. The pilot makes a temporary Git clone under `~/workspaces` and creates a fresh vault. It verifies ten file-selection tasks against actual files and implementation markers in the clone. Five tasks include a superseded location. Both readers use the same path-selection rule on the evidence returned by their respective clients.

```bash
mkdir -p out/pilot
cargo run --locked -p amk --example lab -- repo-pilot --out out/pilot/repo.json
cargo run --locked -p amk --example lab -- heldout --profile --notes 10000 --out out/pilot/profile.json
```

The [pilot results](../eval/reports/repository-pilot.json) record the source commit and each selected file. The backend restarted before each of two rounds. Direct Basic Memory text search and the AMK brief both produced 10/10 correct selections in each round with zero obsolete locations. These are deterministic file-selection tasks, so a hosted reader could behave differently. Counts of real user corrections require observation over time.

The profiler records elapsed time per query for backend search, note reads, the Rust resolver and remaining adapter work. The sample includes answerable and empty queries. Index construction and opening the backend connection are timed separately.


## Alternating-order latency comparison

Use a full Git checkout containing baseline commit `8047065`. Both versions receive the same input, resolver, Basic Memory process and open text index. Each query is timed twice in alternating order, balanced across families for each world and time cut. The runner checks both complete response packets and the expected answer or abstention. Query time includes the adapter and the backend calls. The initial import, index build and opening the session are outside those timings. The baseline predates the current empty-result diagnostic. Strict packet comparison reports that difference. Pass `--allow-empty-reason` to accept the two documented historical-miss reasons, record each one in the paired output and continue checking all other fields.

```bash
cargo build --locked
mkdir -p out/paired
cargo run --locked -p amk --example lab -- heldout --notes 10000 --paired-latency --allow-empty-reason --out out/paired/latency.json
cargo run --locked -p amk --example retrieval -- latency out/paired/latency.json
```
