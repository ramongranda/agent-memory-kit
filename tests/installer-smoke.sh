#!/usr/bin/env bash
set -Eeuo pipefail

REPO_ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
TEST_HOME="$(mktemp -d "${RUNNER_TEMP:-/tmp}/agent-memory-kit-home.XXXXXX")"
FAKE_BIN="$(mktemp -d "${RUNNER_TEMP:-/tmp}/agent-memory-kit-bin.XXXXXX")"
ORIGINAL_PATH="$PATH"

mkdir -p "$TEST_HOME/.codex" "$TEST_HOME/.copilot"
printf '# Existing Codex rules\n' > "$TEST_HOME/.codex/AGENTS.md"
printf '# Existing Copilot rules\n' > "$TEST_HOME/.copilot/copilot-instructions.md"

cat > "$FAKE_BIN/codex" <<'CODEX'
#!/usr/bin/env bash
set -Eeuo pipefail
if [[ "${1:-}" == mcp && "${2:-}" == list ]]; then
  printf 'NAME COMMAND\n'
  if [[ -f "$HOME/codex-basic-memory-added" ]]; then
    printf 'basic-memory basic-memory\n'
  fi
  exit 0
fi
if [[ "${1:-}" == mcp && "${2:-}" == add ]]; then
  printf '%s\n' "$@" > "$HOME/codex-mcp-args"
  : > "$HOME/codex-basic-memory-added"
  exit 0
fi
exit 1
CODEX
chmod 0755 "$FAKE_BIN/codex"

cat > "$FAKE_BIN/copilot" <<'COPILOT'
#!/usr/bin/env bash
exit 0
COPILOT
chmod 0755 "$FAKE_BIN/copilot"

export HOME="$TEST_HOME"
export PATH="$FAKE_BIN:$ORIGINAL_PATH"

"$REPO_ROOT/install.sh"

export PATH="$HOME/.local/bin:$PATH"
test -x "$HOME/.local/bin/basic-memory"
test -x "$HOME/.local/opt/agent-memory-kit/bref/bin/bref"
test -x "$HOME/.local/bin/bref"
test -f "$HOME/.local/share/applications/dev.andrea.Bref.desktop"

basic-memory project list --local --json > "$HOME/projects.json"
python3 - "$HOME/projects.json" "$HOME/Obsidian/SharedAgentMemory" <<'PY'
import json
import os
import sys

projects = json.load(open(sys.argv[1], encoding="utf-8"))["projects"]
expected = os.path.realpath(sys.argv[2])
project = next(item for item in projects if item["name"] == "global")
actual = os.path.realpath(os.path.expanduser(project.get("local_path") or project.get("path") or ""))
assert actual == expected, (actual, expected)
PY

python3 - "$HOME/.copilot/mcp-config.json" <<'PY'
import json
import sys

config = json.load(open(sys.argv[1], encoding="utf-8"))
server = config["mcpServers"]["basic-memory"]
assert server["args"] == ["mcp", "--project", "global"]
assert server["type"] == "stdio"
PY

grep -q 'Existing Codex rules' "$HOME/.codex/AGENTS.md"
grep -q 'Existing Copilot rules' "$HOME/.copilot/copilot-instructions.md"
grep -q 'BEGIN agent-memory-kit managed section' "$HOME/.codex/AGENTS.md"
grep -q 'BEGIN agent-memory-kit managed section' "$HOME/.copilot/copilot-instructions.md"
grep -q 'basic-memory' "$HOME/codex-mcp-args"

python3 "$REPO_ROOT/scripts/merge-instructions.py" \
  "$HOME/.codex/AGENTS.md" "$REPO_ROOT/templates/shared-memory-instructions.md"
python3 "$REPO_ROOT/scripts/merge-copilot-mcp.py" \
  "$HOME/.copilot/mcp-config.json" "$HOME/.local/bin/basic-memory" global

[[ "$(grep -c 'BEGIN agent-memory-kit managed section' "$HOME/.codex/AGENTS.md")" == 1 ]]
echo 'PASS: clean Ubuntu install, Basic Memory project, Bref build, Codex/Copilot setup, and idempotent merges.'
