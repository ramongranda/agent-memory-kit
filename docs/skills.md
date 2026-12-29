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
