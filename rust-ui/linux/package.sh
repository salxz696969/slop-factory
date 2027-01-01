#!/bin/sh
# Makes the program for Linux in rust-ui/target/linux, with `slop` inside it, as a release has it:
#   slop-factory-linux-x86_64        what the app takes when it updates itself
#   slop-factory-linux-x86_64.tar.gz the same as `slop-factory-setup`, which asks and installs itself
#   VERSION-linux.txt                which update.rs reads
# It needs the glibc of the computer that built it, or a newer one.
set -eu
cd "$(dirname "$0")/.."

built=${CARGO_TARGET_DIR:-target}
cargo build --release --locked --bin slop
cli=$(cd "$built/release" && pwd)/slop
SLOP_FACTORY_CLI_BINARY=$cli cargo build --release --locked --bin slop-factory
version=$("$cli" --version | grep -oE '[0-9]+(\.[0-9]+)+' | head -1)

out="$built/linux"
file=slop-factory-linux-$(uname -m)
rm -rf "$out"
mkdir -p "$out/slop-factory"
cp "$built/release/slop-factory" "$out/$file"
cp "$out/$file" "$out/slop-factory/slop-factory-setup"
chmod 755 "$out/$file" "$out/slop-factory/slop-factory-setup"
tar -C "$out" -czf "$out/$file.tar.gz" slop-factory
rm -r "$out/slop-factory"
printf '%s for Linux, version %s\n\nSHA-256: %s\nCommit:  %s\n' "$file" "$version" \
  "$(sha256sum "$out/$file" | cut -d' ' -f1)" "$(git rev-parse HEAD 2>/dev/null || echo unknown)" | tee "$out/VERSION-linux.txt"
