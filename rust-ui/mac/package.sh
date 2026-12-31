#!/bin/sh
# Makes "Slop Factory.app" for this Mac in rust-ui/target/mac. With --install it also goes to ~/Applications.
# The app is signed for this Mac only: another one refuses it until it is signed with an Apple certificate.
set -eu
cd "$(dirname "$0")/.."

cargo build --release --locked --bin slop-factory --bin slop
built=${CARGO_TARGET_DIR:-target}
version=$("$built/release/slop" --version | grep -oE '[0-9]+(\.[0-9]+)+' | head -1)
app="$built/mac/Slop Factory.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
# The app puts `slop` on the path of the terminal when it finds it beside itself.
cp "$built/release/slop-factory" "$built/release/slop" "$app/Contents/MacOS/"
sed "s/@VERSION@/$version/" mac/Info.plist > "$app/Contents/Info.plist"

icons="$built/mac/icon.iconset"
mkdir -p "$icons"
for size in 16 32 128 256 512; do
  for scale in 1 2; do
    side=$((size * scale))
    name="icon_${size}x${size}$([ $scale = 2 ] && echo @2x || true).png"
    sips -z $side $side ../assets/prod/black-macos-1024.png --out "$icons/$name" > /dev/null
  done
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/icon.icns"
rm -r "$icons"
codesign --force --deep --sign - "$app"

if [ "${1:-}" = --install ]; then
  mkdir -p "$HOME/Applications"
  installed="$HOME/Applications/Slop Factory.app"
  rm -rf "$installed"
  cp -R "$app" "$installed"
  app=$installed
fi
echo "$app"
