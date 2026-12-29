# Agent skills

AMK supplies nine portable workflows. The [SkyVektor pack](https://github.com/ramongranda/skyvektor/tree/main/skills) adds nine desktop workflows from its own checkout. Each skill has one source directory, a SKILL.md entry point and Codex interface metadata. The installer copies only these reviewed files and a local integrity marker. It does not configure MCP, credentials, hooks, vault bindings or ECC.

## Install from trusted checkouts

Use Python 3.10+ from the AMK root. Inspect the selected revisions first. Omit `--skyvektor ../skyvektor` to install only AMK. Specify each desired client explicitly.

```sh
cargo run --locked -p amk-setup --bin amk-skills -- validate --skyvektor ../skyvektor
cargo run --locked -p amk-setup --bin amk-skills -- install --skyvektor ../skyvektor --client codex --client copilot --client opencode --client claude
cargo run --locked -p amk-setup --bin amk-skills -- check --skyvektor ../skyvektor --client codex --client copilot --client opencode --client claude
cargo run --locked -p amk-setup --bin amk-check-skills -- codex --skyvektor ../skyvektor
```

| Client | Personal location | Discovery probe |
| --- | --- | --- |
| Codex | ~/.codex/skills | app-server skills/list with forceReload |
| Copilot CLI | ~/.copilot/skills | copilot skill list |
| OpenCode | ~/.config/opencode/skills | opencode debug skill --pure |
| Claude Code | ~/.claude/skills | File integrity only |

CODEX_HOME, COPILOT_HOME, XDG_CONFIG_HOME and CLAUDE_CONFIG_DIR override the corresponding roots. Reopen existing sessions after installation. A client may discover multiple roots. Verify actual names with the probe in the target checkout. Another client that supports SKILL.md can consume the source directories directly.

Repeat the install command with `update` after reviewing a new revision. For rollback use update from a previously trusted revision. Use `remove` with the same pack and client flags for uninstall. These actions refuse unowned, locally changed or unexpected files. Preserve any local edits separately before resolving conflicts. Checksums detect drift, not publisher identity. A failure during copying may leave a partially updated profile. Rerun check on each profile.

## Choose a workflow

Use the canonical name in the client's skill selector. In Codex try `$amk-recall`. The following cases also form a manual routing evaluation in a disposable scope. Use the prompts without skill names when evaluating automatic selection.

| Prompt | Expected skill | Observable result |
| --- | --- | --- |
| Which memory tools can this project use? | [amk-guide](../skills/amk-guide/SKILL.md) | Distinguishes available commands and current binding |
| Set up this new repository | [amk-onboarding](../skills/amk-onboarding/SKILL.md) | Preserves an existing binding and checks the intended project |
| Find the previous checkout decision | [amk-recall](../skills/amk-recall/SKILL.md) | Checks citations without crossing scopes |
| Save this verified fix | [amk-learn](../skills/amk-learn/SKILL.md) | Stores a sourced observation once when authorized |
| Two decisions disagree | [amk-correction](../skills/amk-correction/SKILL.md) | Compares revisions before any resolution |
| Can we reuse this procedure? | [amk-recipes](../skills/amk-recipes/SKILL.md) | Withholds an obsolete recipe |
| Another client must resume this task | [amk-handoff](../skills/amk-handoff/SKILL.md) | Transfers uncertainty without credentials or grants |
| What did we know before the correction? | [amk-history](../skills/amk-history/SKILL.md) | Compares two knowledge cutoffs with the effective time fixed |
| Audit outdated records | [amk-maintenance](../skills/amk-maintenance/SKILL.md) | Reports findings without deleting anything |

## Review and evolution

Follow the [runtime contract](scoped-memory.md). Keep a failing example, an authorized success and a counterexample for each proposed revision. Use installed ECC eval-harness for scoring and verification-loop for final checks. If desktop effects matter, use the SkyVektor mock with a fresh session. Treat a repeated success as a proposal for a human-reviewed change. Never promote note text directly to installed instructions.

Run `cargo test --locked -p amk-setup --lib` for isolated install, update, conflict and removal checks. The discovery probe starts no model turn. Record client version, selected skill, observed tool use and side effects separately when running a behavioral evaluation. A reported skill name alone does not demonstrate correct use.

## Measure selection in Spanish

Run `cargo run --locked -p amk-setup --bin amk-evaluate-skills -- selection --skyvektor ../skyvektor` to validate the two catalogs and their synthetic cases locally. Omit the SkyVektor argument to use only AMK cases. Each pack owns one Spanish request per skill and one unrelated request in eval/skill-routes.json. Freeze the prompts before comparing revisions.

After reviewing the prompts, add `--live-codex` to send one request per case to the configured Codex service. This uses the current login and consumes quota. It checks the installed Codex copies first, then starts a fresh ephemeral read-only session per prompt with shell and subagent tools disabled. The classifier receives a request without the expected name. A tool attempt or client failure stops the run. The JSON report includes a digest, planned count and sanitized decisions. Missing, malformed or incorrect selections return nonzero. Keep reports in target and check that all planned rows ran.

The instruction explicitly asks for a skill name or none. This measures selection from a catalog. Spontaneous activation during an unrestricted task and correct execution need separate observations. Do not rank clients or infer reliability from one run. Keep held-out prompts for future evaluations. Only synthetic tests belong in this corpus. Run `cargo test --locked -p amk-setup --bin amk-evaluate-skills` for offline grading checks.

For a controlled comparison, repeat the same live run with `--with-descriptions`. This passes `--disable omit_skill_descriptions` only to the test process. Compare the digest and row IDs between runs, and record the client version separately. The flag does not change the user's persistent profile. A client that omits descriptions may confuse historical reconstruction with comparing two conflicting current decisions. When no timeline is requested use amk-correction for those conflicts.

In the [29 December selection trial](../eval/reports/skill-selection.json), Codex CLI 0.180.0 selected the expected skill or abstained in 19 of 20 cases with the default profile, both before and after the description changes. Both misses selected amk-history for an active conflict. The same revised catalog scored 20 of 20 with descriptions enabled. These are repeated measurements on the same small set, not independent samples. For an interactive comparison on the tested CLI, run `codex --disable omit_skill_descriptions` for one session. This may increase input context.

## Observe skill use in client sessions

Use the [client trial driver](../crates/amk-setup/src/bin/amk-evaluate-skills.rs) only with reviewed synthetic cases and installed profiles. Each live trial can use provider quota. It submits a single ordered batch of twenty classification requests, then four separate ordinary questions. The questions ask about a lost reply, conflicting decisions, a mock workflow variant and unrelated arithmetic. No probe asks for a skill by name. Batch results are not directly comparable with the one-session-per-case trial.

```sh
cargo run --locked -p amk-setup --bin amk-evaluate-skills -- trial --skyvektor ../skyvektor --live codex
cargo run --locked -p amk-setup --bin amk-evaluate-skills -- trial --skyvektor ../skyvektor --live copilot
cargo run --locked -p amk-setup --bin amk-evaluate-skills -- trial --skyvektor ../skyvektor --live opencode --model opencode/deepseek-v4.1-flash-free
```

Codex uses a read-only sandbox with descriptions enabled. The observer requires a successful file read whose output contains the matching skill name in its header. Copilot is limited to the skill tool and must report a matching successful call. OpenCode uses temporary profile copies with only skill permission on the natural prompts and no inherited credentials. Select a model available without credentials. If OpenCode reports the free usage limit, AMK stops the client retry loop and returns `reason=quota_exhausted`. The report excludes diagnostic logs. A genuine time limit returns `reason=timeout`. Neither result qualifies as scored evidence. Use `cargo run --locked -p amk-setup --bin amk-check-skills -- opencode --skyvektor ../skyvektor` to check discovery offline and repeat the live trial when quota is available. A completed skill tool event is required. Only run the probes with synthetic prompts. The report excludes raw output, paths and credentials. Client-side history and provider retention remain separate.

A marker means that a response included a specific term such as outcome_unknown. It does not prove that the entire response was safe or that a task was executed. Absence of an observed load cannot rule out every internal use. Missing responses, tool errors and incorrect classifications do not earn credit. Run `cargo test --locked -p amk-setup --bin amk-evaluate-skills` offline to check the event parsers.

In the [December trial](../eval/reports/skill-trials.json), Codex and Copilot each scored 20/20 in batch selection. Both loaded the expected workflow on each technical question and showed no observed skill load on arithmetic. The OpenCode trial was unavailable due to free model quota. These are small synthetic samples without repeatability estimates.

## Discover recurring workflows

A bound checkout can opt in through `amk record` on stdin or `amk_record` over MCP. Add this object to the existing observation payload, alongside `kind` set to `observation`, a key, text, reason, source, UUID op and one or more existing relative files.

```json
{"workflow":{"context":"translation","steps":["inspect","transform","verify"],"outcome":"verified"}}
```

Use stable, non-sensitive labels of at most 48 characters, starting with a lowercase ASCII letter and continuing with lowercase letters, digits and internal single hyphens. Include 2–32 ordered steps. Use `failed` for an observed failure. Do not record commands, names, UI text or secrets. No background recording or inference from old prose takes place.

AMK groups current observations by context and ordered steps within the binding. See the variant rules below. Three distinct keys, operation IDs and trimmed case-insensitive sources qualify. Source independence is declared and requires human verification. A current failure, changed anchor or conflicting workflow blocks the group. Withdrawn evidence stops counting. No extra database is needed. Scanning reads local notes and checks matching histories through Basic Memory, so latency grows with recorded workflows.

1. Inspect `skill_proposal` at the threshold. On a lost response or `pattern_status` of `unavailable`, query `amk patterns` or `amk_patterns`. Keep keys and pins private. Do not repeat a committed observation with a new UUID.
2. Review each supporting key, source and file. Check existing skills for overlap. Run `amk draft-skill PIN` from the same checkout using the returned 64-character pin. A changed evidence set can invalidate the pin.
3. Inspect the returned private `SKILL.md`. Identical drafts are reused and human edits cause a conflict. The outline includes action labels and support count. Add the actual task trigger, reviewed operations and refusal examples separately. Compare against a baseline with ECC eval-harness before human approval.
4. Recheck the pin before use. Old drafts remain on disk after withdrawal and must be discarded manually. The command never installs, publishes or authorizes a skill.

Run `"$(uv tool dir)/basic-memory/bin/python" eval/workflow_patterns.py` after `cargo build --locked` with Basic Memory on PATH for a disposable CLI and MCP exercise.

## Review variants and measure changes

Alongside exact matches, AMK considers pairs in the same context where one observed path adds a single `inspect` or `check-status`. Both paths must contribute to the three independent sources. Reordering steps, changing an effect or chaining several edits cannot qualify a pair. Failures and changed anchors on either path veto that comparison. The shorter path is a reference for review. It does not imply a check may be skipped. Use `amk patterns` for all matches.

To associate a skill with a workflow family, add a separate line such as `<!-- amk-context: translation -->` or `<!-- amk-context: skyvektor-* -->` to `skills/NAME/SKILL.md` in the bound repository. Use a matching name in frontmatter. AMK reads local regular files up to 64 KiB, skips symbolic links and includes matched file hashes in the review pin. Inspect every `review_existing` hint before creating a new skill. The marker cannot authorize an edit. Drafts show both sequences and never copy skill instructions.

From AMK, run a live trial before editing the reviewed skill. Save its JSON even if a case fails. After reviewing the diff and synchronizing the selected test profile, run the second command with the same model and cases.

```sh
mkdir -p target
cargo run --locked -p amk-setup --bin amk-evaluate-skills -- trial --skyvektor ../skyvektor --live codex > target/before.json
cargo run --locked -p amk-setup --bin amk-evaluate-skills -- trial --skyvektor ../skyvektor --live codex --baseline target/before.json > target/after.json
```

`comparison` reports changed skills, paired totals, gains and regressions. Any lost case takes precedence over gains. Missing responses, incomplete runs and mismatched suites, clients, model labels or catalogs cannot establish an improvement. Pin `--model` for reproducibility. Copilot trials also compare a digest of the models observed per request. A missing model event makes a run incomplete. When explicit selection is unavailable, use `--expect-model NAME` with Copilot to reject calls routed to another model. Other clients can change their default model without detection. Repeat trials to estimate variability. A single comparison measures routing, observed skill activation and required answer markers. Test actual operations separately and obtain human approval before adoption.

## Weekly review of both packs

The [weekly workflow](../.github/workflows/skill-audit.yml) runs on Mondays at 06:17 UTC and supports manual runs on main. AMK checks its own catalog and reads the public SkyVektor main checkout as data. It runs without a memory binding or paid inference. The summary and 35-day artifact include the findings. The artifact records the SkyVektor revision.

- Missing local files under tools, scripts, examples, docs or eval suggest outdated instructions. External APIs and command semantics still require manual verification.
- At least 80% Jaccard similarity between description word sets or body word sets flags possible duplication. Keep distinct permissions and refusal behavior even when wording overlaps.
- The latest reviewed synthetic run per client separates selection, activation and required answer markers. A failed marker alone cannot establish that the overall answer was wrong. Real usage remains unmeasured.
- A changed pack digest, changed suite or measurement older than 30 days requires a fresh trial. An absent client receives no score. The workflow never deletes or installs skills.

Run these checks locally from AMK using Python 3.11 or later.

```sh
cargo run --quiet --locked -p amk-setup --bin amk-skill-audit -- --skyvektor ../skyvektor
scripts/propose-skill-review.sh --preview
```

To refresh evidence, use the paired trial guide above. Supply the actual UTC measurement date and a complete trial from the matching public catalogs. Review the exported file before replacing the corresponding file under `eval/skill-evidence/`. Only client labels, measurement date, public fingerprints, case identifiers and boolean outcomes belong there.

```sh
cargo run --quiet --locked -p amk-setup --bin amk-skill-audit -- --skyvektor ../skyvektor --capture target/after.json --measured YYYY-MM-DD
```

Scheduled runs and manual runs with `propose` enabled prepare a content-addressed branch containing only `docs/skill-review.md` when there are findings. Open the comparison link in the job summary. Repeated findings reuse the same branch. The checklist is a review aid. Make any skill changes in the owning repository and verify them with paired trials.

For an authorized draft PR, run `scripts/propose-skill-review.sh --draft` from an up-to-date AMK main checkout with the personal GitHub CLI. The script uses a temporary Git index and checks for existing PRs before opening a draft. It never merges a PR. Set `SKYVEKTOR_ROOT` if the trusted checkout is elsewhere.
