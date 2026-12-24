#!/bin/sh
# Puts the folder made by build.sh on the branch cloud/tauri-build, in parts: tauri/pack.sh <folder>
set -eu
folder=$(realpath "${1:?Name the folder that build.sh made.}")
here=$(cd "$(dirname "$0")" && pwd)
branch=cloud/tauri-build
name=slop-factory-tauri.zip
work=$(mktemp -d)
test -f "$folder/COMMIT.txt"

(cd "$(dirname "$folder")" && zip -qr -6 "$work/$name" "$(basename "$folder")")
cd "$here/.."
if git fetch -q origin "$branch"; then
  git worktree add -q --detach "$work/tree" FETCH_HEAD
  git -C "$work/tree" rm -rqf .
else
  git worktree add -q --detach "$work/tree"
  git -C "$work/tree" checkout -q --orphan pack-tauri
  git -C "$work/tree" rm -rqf .
fi
cd "$work/tree"
sha256sum "$work/$name" | cut -d' ' -f1 > "$name.sha256"
split -b 45000000 -d -a 2 "$work/$name" "$name."
cp "$folder/COMMIT.txt" "$folder/START.txt" .
cp "$here/join-tauri.ps1" .
git add -A
git commit -q --no-verify -m "Tauri version for Windows from $(cut -c1-8 COMMIT.txt)"
git push origin "HEAD:refs/heads/$branch"
ls -l
cd "$here/.."
git worktree remove --force "$work/tree"
rm -r "$work"
