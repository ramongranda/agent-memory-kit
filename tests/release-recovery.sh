#!/usr/bin/env bash
# Each phase runs on a separate disposable GitHub runner.
set -Eeuo pipefail
stage=${1:?expected backup or restore}
[[ $stage == backup || $stage == restore ]]
[[ $RELEASE_TAG =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.-]+)?$ ]]
archive="agent-memory-kit-$RELEASE_TAG-ubuntu-x86_64.tar.gz"
tmp=$(mktemp -d)
cd "$tmp"
gh release download "$RELEASE_TAG" --repo "$GITHUB_REPOSITORY" -p "$archive" -p "$archive.sha256"
sha256sum -c "$archive.sha256"
tar -xzf "$archive"
project="recovery-$stage"
AGENT_MEMORY_PROJECT="$project" "./${archive%.tar.gz}/install.sh" --vault "$tmp/vault"
export PATH="$HOME/.local/bin:$PATH"
git init -q "$tmp/$project"
cd "$tmp/$project"

snapshot="$RUNNER_TEMP/project.amkb"
marker="Portable recovery fixture for run $GITHUB_RUN_ID"
if [[ $stage == backup ]]; then
  amk bind --project "$project"
  record() {
    jq -nc --arg key "$1" --arg text "$2" --arg op "$(cat /proc/sys/kernel/random/uuid)" \
      '{key:$key,text:$text,op:$op,source:"release-recovery",reason:"Synthetic recovery fixture"}' | amk record
  }
  record retained "$marker" | jq -e '.status == "created"'
  checksum=$(record retired "Retired fixture" | jq -er 'select(.status == "created").checksum')
  jq -nc --arg sum "$checksum" '{key:"retired",checksum:$sum,apply:true}' | amk forget | jq -e '.status == "deleted"'
  printf "Fresh Markdown fixture\n" > "$tmp/vault/fresh.md"
  amk backup "$snapshot" | jq -e '.status == "created" and .markers >= 1'
  exit
fi

# Simulate a later edit by a second agent in a different checkout.
(
  vault="$tmp/occupied"
  conflict="Global/Agent Memory Policy.md"
  mkdir -p "$vault/Global"
  basic-memory project add occupied "$vault" --local
  printf "Revised decision by the destination agent\n" > "$vault/$conflict"
  cp -a "$vault" "$tmp/before"
  git init -q "$tmp/occupied-checkout"
  cd "$tmp/occupied-checkout"
  amk restore "$snapshot" --project occupied | jq -e --arg path "$conflict" \
    '.status == "conflict" and .conflicts == [$path] and .new_files > 0'
  diff -r "$tmp/before" "$vault"
  if amk restore "$snapshot" --project occupied --apply; then
    echo "Restore unexpectedly accepted a conflicting note" >&2
    exit 1
  fi
  diff -r "$tmp/before" "$vault"
)

# Import into a new vault. The installer seeds its own project with a policy note.
project=restored-project
mkdir "$tmp/import"
basic-memory project add "$project" "$tmp/import" --local
amk restore "$snapshot" --project "$project" | jq -e '.status == "preview" and .new_files > 0'
amk restore "$snapshot" --project "$project" --apply | jq -e '.status == "restored" and .new_files > 0'
amk restore "$snapshot" --project "$project" --apply | jq -e '.status == "restored" and .new_files == 0'
echo '{"key":"retired"}' | amk review | jq -e '.status == "empty"'
printf "Edited after indexing\n" >> "$tmp/import/fresh.md"
amk restore "$snapshot" --project "$project" | jq -e '.status == "conflict" and .conflicts == ["fresh.md"]'
cp "$tmp/import/fresh.md" "$tmp/edited.md"
if amk restore "$snapshot" --project "$project" --apply; then
  echo "Restore unexpectedly accepted a post-index edit" >&2
  exit 1
fi
cmp "$tmp/edited.md" "$tmp/import/fresh.md"

coproc SERVER { amk mcp; }
send() { printf '%s\n' "$1" >&"${SERVER[1]}"; }
receive() { IFS= read -r -t 90 reply <&"${SERVER[0]}"; }
send '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"release-recovery","version":"1"}}}'
receive
jq -e '.id == 1 and .result.capabilities.tools != null' <<<"$reply"
send '{"jsonrpc":"2.0","method":"notifications/initialized"}'
send '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"amk_brief","arguments":{"task":"retained"}}}'
receive
jq -e --arg marker "$marker" '.id == 2 and (.result.isError != true) and
  (.result.content[0].text | fromjson | .status == "ok" and any(.. | strings; . == $marker))' <<<"$reply"
