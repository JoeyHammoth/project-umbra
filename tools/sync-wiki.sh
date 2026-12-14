#!/usr/bin/env bash
# Publishes docs/wiki/ to the repository's wiki.
#
# The wiki is a separate git repository, and it is not reviewed, so the sources
# live here where a change can go through a pull request. This script is the one
# step between a merged change and the published page.
#
# Usage, from the repository root:
#
#   export GH_TOKEN=...        # a token with a scope that can push the wiki
#   bash tools/sync-wiki.sh    # or: bash tools/sync-wiki.sh --dry-run
#
# The `--dry-run` form prints what would change and pushes nothing. The script
# mirrors `docs/wiki/`: a page deleted there is deleted from the wiki, because a
# stale page that still answers a search is worse than a 404.
#
# GitHub Pages cannot serve a wiki, and the wiki is not indexed by search engines
# below 500 stars, so the docs folder stays canonical and this is the community
# surface: FAQ, troubleshooting, recipes, and the short versions of reference
# pages that link back to their canonical document.

set -euo pipefail

cd "$(dirname "$0")/.." || exit 1

dry_run=0
[ "${1:-}" = "--dry-run" ] && dry_run=1

src=docs/wiki
[ -d "$src" ] || { echo "no $src directory" >&2; exit 1; }

# OWNER/REPO from the origin URL, so a fork publishes to its own wiki.
origin=$(git config --get remote.origin.url)
slug=$(printf '%s' "$origin" | sed -E 's#(git@github.com:|https://github.com/)##; s#\.wiki\.git$##; s#\.git$##')
[ -n "$slug" ] || { echo "cannot read the repository from '$origin'" >&2; exit 1; }

if [ "$dry_run" -eq 0 ]; then
    [ -n "${GH_TOKEN:-}" ] || {
        echo "GH_TOKEN is not set; the wiki is a separate repository and needs its own push" >&2
        exit 1
    }
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

auth="https://x-access-token:${GH_TOKEN:-}@github.com/${slug}.wiki.git"
plain="https://github.com/${slug}.wiki.git"

if [ "$dry_run" -eq 1 ]; then
    clone_url=$plain
else
    clone_url=$auth
fi

if ! git clone -q "$clone_url" "$work/wiki" 2>/dev/null; then
    echo "the wiki repository does not exist yet; create its first page in the GitHub" >&2
    echo "UI, then run this again." >&2
    exit 1
fi

# Mirror, not merge: pages removed from the source must disappear.
find "$work/wiki" -mindepth 1 -maxdepth 1 ! -name .git -exec rm -rf {} +
cp "$src"/*.md "$work/wiki"/

cd "$work/wiki"
if git diff --quiet && [ -z "$(git status --porcelain)" ]; then
    echo "wiki already matches $src"
    exit 0
fi

git add -A
git -c user.name="${WIKI_BOT_NAME:-docs-bot}" \
    -c user.email="${WIKI_BOT_EMAIL:-docs-bot@users.noreply.github.com}" \
    commit -q -m "docs(wiki): publish docs/wiki from ${GITHUB_SHA:-local}"

if [ "$dry_run" -eq 1 ]; then
    echo "dry run: would publish"
    git --no-pager diff --stat HEAD~1
    exit 0
fi

git push -q origin HEAD
echo "published $src to https://github.com/${slug}/wiki"
