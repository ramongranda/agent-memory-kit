#!/usr/bin/env bash
set -euo pipefail
binary=$(cargo test --locked -p amk-vault --lib --no-run --message-format=json |
  jq -er 'select(.reason == "compiler-artifact" and .target.name == "amk_vault" and .profile.test) | .executable')
test -x "$binary"
sandbox=$(mktemp -d)
trap 'rm -rf "$sandbox"' EXIT
env -i HOME="$sandbox" PATH=/usr/bin:/bin XDG_RUNTIME_DIR="$sandbox" dbus-run-session -- bash -ec '
  printf fixture | gnome-keyring-daemon --foreground --unlock --components=secrets >/dev/null &
  daemon=$!
  trap "kill $daemon" EXIT
  sleep 1
  "$1" --ignored --exact native_roundtrip
' _ "$binary"
