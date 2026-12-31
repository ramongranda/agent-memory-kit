#!/usr/bin/env bash
set -euo pipefail
cargo test --locked -p amk-vault --no-run
sandbox=$(mktemp -d)
trap 'rm -rf "$sandbox"' EXIT
binary=$(find target/debug/deps -type f -executable -name 'amk_vault-*' | head -1)
env -i HOME="$sandbox" PATH=/usr/bin:/bin XDG_RUNTIME_DIR="$sandbox" dbus-run-session -- bash -ec '
  printf fixture | gnome-keyring-daemon --foreground --unlock --components=secrets >/dev/null &
  daemon=$!
  trap "kill $daemon" EXIT
  sleep 1
  "$1" --ignored native_roundtrip
' _ "$binary"
