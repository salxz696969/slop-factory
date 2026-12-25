#!/usr/bin/env bash
# Puts a build from trial/build-electron.sh on the branch cloud/electron-build, as parts of a zip.
# Usage: trial/pack-electron.sh <output folder of the build>
set -euo pipefail
cd "$(dirname "$0")/.."
build=${1:?output folder of the build}/win-unpacked
commit=$(cat "$1/COMMIT.txt")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

mkdir "$work/parts"
cp -r "$build" "$work/slop-factory-electron"
(cd "$work" && zip -q -r app.zip slop-factory-electron)
split -b 45000000 -d -a 2 "$work/app.zip" "$work/parts/slop-factory-electron.zip."
(cd "$work" && sha256sum app.zip | cut -d' ' -f1) > "$work/parts/slop-factory-electron.zip.sha256"
echo "$commit" > "$work/parts/COMMIT.txt"
cp trial/join-electron.ps1 "$work/parts/"

export GIT_INDEX_FILE="$work/index"
git --work-tree="$work/parts" add -A -f .
tree=$(git write-tree)
unset GIT_INDEX_FILE
branch=cloud/electron-build
parent=$(git ls-remote origin "refs/heads/$branch" | cut -f1)
[ -z "$parent" ] || git fetch -q --depth 1 origin "$branch"
new=$(git commit-tree "$tree" ${parent:+-p "$parent"} -m "Windows build of the Electron app from ${commit:0:8}")
git push origin "$new:refs/heads/$branch"
