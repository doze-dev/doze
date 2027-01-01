#!/usr/bin/env bash
# The pull request on the Homebrew tap for a release, from the files homebrew.ts made:
#
#   tools/release/tap.sh VERSION DIR WORDS      (GH_TOKEN: contents and pull requests on doze-dev/homebrew-tap)
#
# It can be run again after it stopped anywhere: the branch doze-VERSION is this script's own and is written anew, a pull
# request is opened only when none is open, and a tap that has the files already is a good end. It never writes to main.
set -euo pipefail
version=$1 files=$(cd "$2" && pwd) words=$3
here=$(cd "$(dirname "$0")" && pwd)
repo=doze-dev/homebrew-tap
branch="doze-$version"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
gh repo clone "$repo" "$work/tap" -- --quiet --depth 1
# A name in the tap never goes back to an older version.
bun "$here/homebrew.ts" --version "$version" --from "$files" --tap "$work/tap"
cd "$work/tap"
git config user.name "doze-release-bot"
git config user.email "hello@doze-dev.com"
git switch --quiet -c "$branch"
git add Formula Casks
if git diff --cached --quiet; then
	echo "the tap has these files already: there is nothing to merge"
	exit 0
fi
git commit --quiet -m "doze $version"
gh auth setup-git
git push --quiet --force origin "$branch"
if [ "$(gh pr list -R "$repo" --head "$branch" --state open --json number --jq length)" != 0 ]; then
	echo "the pull request of $branch is open already, and has these files now"
	exit 0
fi
gh pr create -R "$repo" --base main --head "$branch" --title "doze $version" --body "$words"
