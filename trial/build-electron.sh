#!/usr/bin/env bash
# Builds the Electron version for Windows x64 on Linux, as a folder that runs without installing.
# Needs: Node 26.15.1 and vite-plus 1.9.0 on PATH, `vp i` done, rustup, gcc-mingw-w64-x86-64, wine.
# Usage: trial/build-electron.sh <output folder>
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?output folder}
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "Commit first, so that the build can be traced back to a commit." >&2
  exit 1
fi
commit=$(git rev-parse HEAD)
rm -f "$out/COMMIT.txt"

export WINEDEBUG=-all
# The builder expects the MSVC target. The GNU one needs no Microsoft files and runs the same.
rustup target add x86_64-pc-windows-gnu
target=native/resource-monitor/target
cargo build --locked --release --manifest-path native/resource-monitor/Cargo.toml \
  --target x86_64-pc-windows-gnu
mkdir -p "$target/x86_64-pc-windows-msvc/release"
cp "$target/x86_64-pc-windows-gnu/release/t3-resource-monitor.exe" \
  "$target/x86_64-pc-windows-msvc/release/"

vp run build:desktop:bundle
T3CODE_DESKTOP_REUSE_RESOURCE_MONITOR=1 node scripts/build-desktop-artifact.ts \
  --platform win --arch x64 --target dir --skip-build --output-dir "$out"
trial/make-compile-cache.sh "$out/win-unpacked"
echo "$commit" > "$out/COMMIT.txt"
