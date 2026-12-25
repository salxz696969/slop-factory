#!/bin/bash
# Builds the Windows program of a commit and puts it on the branch cloud/rust-full-browser-build:
#   pack-browser.sh <work folder> [commit] [--build-only]
# It builds in a checkout of its own, so that what is changed meanwhile does not get in. Not on the laptop.
set -eu
work=$(realpath -m "$1"); repo=$(cd "$(dirname "$0")/../.." && pwd)
commit=$(git -C "$repo" rev-parse "${2:-HEAD}")
branch=cloud/rust-full-browser-build
target=x86_64-pc-windows-gnu
mkdir -p "$work"
[ -e "$work/source" ] || git -C "$repo" worktree add -q --detach "$work/source" "$commit"
git -C "$work/source" checkout -q --detach "$commit"
(cd "$work/source/rust-ui" && CARGO_TARGET_DIR="$work/target" cargo build --release --locked --target "$target")
[ "${3:-}" != "--build-only" ] || exit 0
program="$work/target/$target/release/slop-factory.exe"
# WebView2 must not be needed to start: its loader is inside the program and is no import of it.
if x86_64-w64-mingw32-objdump -p "$program" | grep -qi "DLL Name: WebView2Loader"; then
  echo "The program needs WebView2Loader.dll to start." >&2; exit 1
fi
loader="$work/source/rust-ui/webview/loader/WebView2Loader.dll"
python3 - "$program" "$loader" <<'P'
import sys
program, loader = (open(name, "rb").read() for name in sys.argv[1:])
assert loader in program, "The loader of WebView2 is not in the program."
P
rm -rf "$work/pack"
git -C "$repo" worktree prune
if git -C "$repo" fetch -q origin "$branch" 2>/dev/null; then
  git -C "$repo" worktree add -q --detach "$work/pack" FETCH_HEAD
else
  git -C "$repo" worktree add -q --detach "$work/pack" "$commit"
  git -C "$work/pack" checkout -q --orphan pack-browser
  git -C "$work/pack" rm -rqf .
fi
cp "$program" "$work/pack/slop-factory.exe"
hash=$(sha256sum "$program" | cut -d' ' -f1)
printf 'Commit:  %s\nBranch:  cloud/rust-full-browser\nSHA-256: %s\nTry it:  rust-ui/NOTES.md, "The browser on the laptop"\n' "$commit" "$hash" > "$work/pack/VERSION.txt"
git -C "$work/pack" add -A
git -C "$work/pack" commit -q --no-verify -m "Windows program from ${commit:0:8}"
git -C "$work/pack" push -q origin "HEAD:refs/heads/$branch"
git -C "$work/pack" log -1 --format='%H %s'; cat "$work/pack/VERSION.txt"
git -C "$repo" worktree remove --force "$work/pack"
git -C "$repo" branch -D pack-browser 2>/dev/null || true
