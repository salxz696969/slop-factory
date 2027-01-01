#!/bin/sh
# Makes "Slop Factory.app" for this Mac in rust-ui/target/mac. With --install it also goes to ~/Applications.
# With --universal it is one app for Apple silicon and Intel. With --pack that one is packed for a release too, as
# slop-factory-mac.zip beside VERSION-mac.txt, which update.rs reads.
# The app has no Apple certificate: a Mac that downloaded it opens it only after "Open Anyway" in the settings of macOS.
set -eu
cd "$(dirname "$0")/.."

built=${CARGO_TARGET_DIR:-target}
# The oldest macOS that it starts on, as in Info.plist.
export MACOSX_DEPLOYMENT_TARGET=12.0
case "${1:-}" in
  --universal | --pack)
    chips="aarch64-apple-darwin x86_64-apple-darwin"
    rustup target add $chips
    for chip in $chips; do
      cargo build --release --locked --target "$chip" --bin slop-factory --bin slop
    done
    made="$built/mac/universal"
    mkdir -p "$made"
    for name in slop-factory slop; do
      lipo -create "$built/aarch64-apple-darwin/release/$name" "$built/x86_64-apple-darwin/release/$name" \
        -output "$made/$name"
    done
    ;;
  *)
    cargo build --release --locked --bin slop-factory --bin slop
    made="$built/release"
    ;;
esac
version=$("$made/slop" --version | grep -oE '[0-9]+(\.[0-9]+)+' | head -1)
app="$built/mac/Slop Factory.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
# The app puts `slop` on the path of the terminal when it finds it beside itself.
cp "$made/slop-factory" "$made/slop" "$app/Contents/MacOS/"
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
elif [ "${1:-}" = --pack ]; then
  # Versions up to 5.0 look for the second name, in the files of a release and in the first lines of the note.
  file=slop-factory-mac.zip
  older=slop-factory-mac-arm64.zip
  ditto -c -k --keepParent "$app" "$built/mac/$file"
  cp "$built/mac/$file" "$built/mac/$older"
  {
    printf '%s for Mac (Apple silicon and Intel), version %s\n' "$file" "$version"
    printf '%s is the same file for older versions, version %s\n' "$older" "$version"
    printf '\nSHA-256: %s\nCommit:  %s\n' "$(shasum -a 256 "$built/mac/$file" | cut -d' ' -f1)" "$(git rev-parse HEAD)"
  } | tee "$built/mac/VERSION-mac.txt"
fi
echo "$app"
