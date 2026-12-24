#!/usr/bin/env bash
# Starts a Windows build once under Wine, so it ships with the compiled code of its first start.
# Needs: wine and Xvfb. Runs without a network and with an empty profile.
# Usage: trial/make-compile-cache.sh <win-unpacked folder>
set -euo pipefail
app=$(realpath "${1:?win-unpacked folder}")
cache="$app/resources/compile-cache"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rm -rf "$cache"
mkdir "$cache"

cat > "$work/run.sh" <<'RUN'
python3 - <<'PY'
import fcntl, socket, struct
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
fcntl.ioctl(s, 0x8914, struct.pack("16sH14x", b"lo", 0x41))
PY
Xvfb :77 -screen 0 1280x800x24 >/dev/null 2>&1 &
screen=$!
export DISPLAY=:77
wineboot -i >/dev/null 2>&1
# The compiled code names the files it came from, so give the app a neutral path.
ln -s "$1" "$WINEPREFIX/dosdevices/s:"
wine "S:/Slop Factory.exe" "--data-dir=Z:$HOME/data" --port=14973 --no-sandbox --disable-gpu \
  >"$HOME/app.log" 2>&1 </dev/null &
# The server writes its part when it is ready, the window 15 seconds after its start.
for _ in $(seq 60); do
  sleep 1
  size=$(du -s "$1/resources/compile-cache" | cut -f1)
  [ "$size" -gt 4000 ] && [ "$size" = "${last:-}" ] && [ "$SECONDS" -gt 35 ] && break
  last=$size
done
wineserver -k || true
kill "$screen"
RUN
env -i PATH=/usr/sbin:/usr/bin:/sbin:/bin HOME="$work" LANG=C.UTF-8 WINEDEBUG=-all \
  WINEPREFIX="$work/wine" unshare -n bash "$work/run.sh" "$app"

count=$(find "$cache" -type f | wc -l)
echo "Compile cache: $count files, $(du -sh "$cache" | cut -f1), in $(ls "$cache" | wc -l) folder(s)."
if [ "$count" -lt 300 ]; then
  tail -20 "$work/app.log" >&2
  echo "The app did not start far enough under Wine." >&2
  exit 1
fi
