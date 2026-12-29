#!/usr/bin/env bash
# Publish only the generated checklist. Never stage the operator's working tree.
set -euo pipefail
cd "$(dirname "$0")/.."
mode=${1:---preview}
case "$mode" in
  --preview|--branch|--draft) ;;
  *) echo 'Expected --preview, --branch or --draft' >&2; exit 2 ;;
esac
repo=ramongranda/agent-memory-kit
sky=${SKYVEKTOR_ROOT:-../skyvektor}
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
python3 scripts/skill_audit.py --skyvektor "$sky" --output "$out"
if ! python3 -c 'import json,sys; sys.exit(not json.load(open(sys.argv[1]))["findings"])' "$out/report.json"; then
  exit 0
fi
branch="review/skills-$(sha256sum "$out/review.md" | cut -c1-16)"
base=$(git rev-parse HEAD)
export GIT_INDEX_FILE="$out/index"
git read-tree "$base"
blob=$(git hash-object -w "$out/review.md")
git update-index --add --cacheinfo "100644,$blob,docs/skill-review.md"
if git diff --cached --quiet "$base"; then exit 0; fi
git diff --cached "$base"
if [[ $mode == --preview ]]; then exit 0; fi
case "$(git remote get-url origin)" in
  "https://github.com/$repo.git"|"https://github.com/$repo"|"git@github.com:$repo.git") ;;
  *) echo 'Expected the AMK origin' >&2; exit 1 ;;
esac
if [[ $(git ls-remote origin refs/heads/main | cut -f1) != "$base" ]]; then
  echo 'Audit requires current origin/main' >&2; exit 1
fi
ref="refs/heads/$branch"
remote=$(git ls-remote origin "$ref" | cut -f1)
if [[ -z $remote ]]; then
  commit=$(git -c user.name='Skill review' -c user.email='41898282+github-actions[bot]@users.noreply.github.com' commit-tree "$(git write-tree)" -p "$base" -m 'Review skill audit findings')
  git push origin "$commit:$ref"
else
  git fetch --no-tags origin "$ref"
  [[ $(git rev-parse FETCH_HEAD:docs/skill-review.md) == "$blob" ]]
  [[ $(git diff --name-only "$base"...FETCH_HEAD) == docs/skill-review.md ]]
fi
echo "https://github.com/$repo/compare/main...$branch?expand=1"
if [[ $mode == --draft ]]; then
  existing=$(gh pr list --repo "$repo" --head "$branch" --state all --json url --jq '.[0].url // empty')
  if [[ -n $existing ]]; then echo "$existing"; exit 0; fi
  gh pr create --repo "$repo" --base main --head "$branch" --draft \
    --title 'Review skill audit findings' --body-file "$out/review.md"
fi
