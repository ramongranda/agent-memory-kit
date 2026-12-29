# Agent skills

AMK supplies nine portable workflows. The [SkyVektor pack](https://github.com/ramongranda/skyvektor/tree/main/skills) adds nine desktop workflows from its own checkout. Each skill has one source directory, a SKILL.md entry point and Codex interface metadata. The installer copies only these reviewed files and a local integrity marker. It does not configure MCP, credentials, hooks, vault bindings or ECC.

## Install from trusted checkouts

Use Python 3.10+ from the AMK root. Inspect the selected revisions first. Omit `--skyvektor ../skyvektor` to install only AMK. Specify each desired client explicitly.

```sh
python3 scripts/skills.py validate --skyvektor ../skyvektor
python3 scripts/skills.py install --skyvektor ../skyvektor --client codex --client copilot --client opencode --client claude
python3 scripts/skills.py check --skyvektor ../skyvektor --client codex --client copilot --client opencode --client claude
python3 scripts/check-skills.py codex --skyvektor ../skyvektor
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

Run `python3 tests/test_skills.py` for isolated install, update, conflict and removal checks. The discovery probe starts no model turn. Record client version, selected skill, observed tool use and side effects separately when running a behavioral evaluation. A reported skill name alone does not demonstrate correct use.

## Measure selection in Spanish

Run `python3 scripts/evaluate_skills.py --skyvektor ../skyvektor` to validate the two catalogs and their synthetic cases locally. Omit the SkyVektor argument to use only AMK cases. Each pack owns one Spanish request per skill and one unrelated request in eval/skill-routes.json. Freeze the prompts before comparing revisions.

After reviewing the prompts, add `--live-codex` to send one request per case to the configured Codex service. This uses the current login and consumes quota. It checks the installed Codex copies first, then starts a fresh ephemeral read-only session per prompt with shell and subagent tools disabled. The classifier receives a request without the expected name. A tool attempt or client failure stops the run. The JSON report includes a digest, planned count and sanitized decisions. Missing, malformed or incorrect selections return nonzero. Keep reports in target and check that all planned rows ran.

The instruction explicitly asks for a skill name or none. This measures selection from a catalog. Spontaneous activation during an unrestricted task and correct execution need separate observations. Do not rank clients or infer reliability from one run. Keep held-out prompts for future evaluations. Only synthetic tests belong in this corpus. Run `python3 tests/test_routes.py` for offline grading checks.

For a controlled comparison, repeat the same live run with `--with-descriptions`. This passes `--disable omit_skill_descriptions` only to the test process. Compare the digest and row IDs between runs, and record the client version separately. The flag does not change the user's persistent profile. A client that omits descriptions may confuse historical reconstruction with comparing two conflicting current decisions. When no timeline is requested use amk-correction for those conflicts.

In the [29 December selection trial](../eval/reports/skill-selection.json), Codex CLI 0.180.0 selected the expected skill or abstained in 19 of 20 cases with the default profile, both before and after the description changes. Both misses selected amk-history for an active conflict. The same revised catalog scored 20 of 20 with descriptions enabled. These are repeated measurements on the same small set, not independent samples. For an interactive comparison on the tested CLI, run `codex --disable omit_skill_descriptions` for one session. This may increase input context.
