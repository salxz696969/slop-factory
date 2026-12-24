#!/bin/sh
# Builds everything for Windows into one folder: tauri/build.sh <new folder>
# Not on the owner's laptop. Needs mingw-w64, the Rust target x86_64-pc-windows-gnu, Node and vp.
set -eu
out=$(realpath -m "${1:?Name a new folder.}")
here=$(cd "$(dirname "$0")" && pwd)
target=x86_64-pc-windows-gnu
test ! -e "$out" || { echo "$out is there already." >&2; exit 1; }

# Three builds that do not depend on each other.
(cd "$here/../apps/web" && vp build --logLevel warn) & web=$!
(cd "$here/../rust" && cargo build --release --locked --target "$target") & server=$!
(cd "$here" && cargo build --release --locked --target "$target") & window=$!
wait "$web"; wait "$server"; wait "$window"

mkdir -p "$out"
cp "$here/target/$target/release/slop-factory-tauri.exe" "$out/Slop Factory.exe"
cp "$here/target/$target/release/WebView2Loader.dll" "$out/"
cp "$here/../rust/target/$target/release/slop-factory-server.exe" "$out/"
cp -r "$here/../apps/web/dist" "$out/web"
find "$out/web" -name '*.map' -delete
cp "$here/../LICENSE" "$here/START.txt" "$out/"
du -sh "$out"
