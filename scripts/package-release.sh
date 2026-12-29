#!/usr/bin/env bash
set -Eeuo pipefail
repo=$(cd -- "$(dirname -- "$0")/.." && pwd)
version=${1:?Usage: package-release.sh vX.Y.Z OUTPUT_DIRECTORY}
[[ $version =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.-]+)?$ && $# == 2 ]] || exit 2
[[ $(uname -sm) == 'Linux x86_64' ]]
mkdir -p "$2"
out=$(realpath "$2")
name="agent-memory-kit-$version-ubuntu-x86_64"
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
dir="$tmp/$name"
mkdir -p "$dir"/{bin,setup/templates,setup/docs}
cd "$repo"
cargo build --locked --release --target-dir "$repo/target"
for bin in amk amk-pilot amk-credentials amk-handoff amk-trace amk-setup; do
  install -m755 "target/release/$bin" "$dir/bin/"
done
install -m755 packaging/install.sh "$dir/install.sh"
install -m755 install.sh "$dir/setup/"
install -m644 templates/*.md "$dir/setup/templates/"
install -m644 docs/clients.md "$dir/setup/docs/"
install -m644 docs/portable-release.md "$dir/README.md"
install -m644 LICENSE "$dir/"
printf '%s\n' "$version" >"$dir/VERSION"
git rev-parse HEAD >"$dir/REVISION"
(cd "$dir" && find . -type f ! -name MANIFEST.sha256 -print0 | LC_ALL=C sort -z | xargs -0 sha256sum > MANIFEST.sha256)
tar -C "$tmp" --sort=name --mtime="@$(git log -1 --format=%ct)" --owner=0 --group=0 --numeric-owner -czf "$out/$name.tar.gz" "$name"
(cd "$out" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
