#!/usr/bin/env bash
# Starts the server of a Windows build once under Wine, so it ships with the compiled code of its first
# start. It also checks that the server stops by itself when the app closes.
# Needs: wine. Runs without a network and with an empty profile.
# Usage: trial/make-compile-cache.sh <win-unpacked folder>
set -euo pipefail
app=$(realpath "${1:?win-unpacked folder}")
here=$(realpath "$(dirname "$0")")
cache="$app/resources/compile-cache"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rm -rf "$cache"
mkdir "$cache" "$work/data"

cat > "$work/run.sh" <<'RUN'
python3 - <<'PY'
import fcntl, socket, struct
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
fcntl.ioctl(s, 0x8914, struct.pack("16sH14x", b"lo", 0x41))
PY
wineboot -i >/dev/null 2>&1
# The compiled code names the files it came from, so give the app a neutral path.
ln -s "$1" "$WINEPREFIX/dosdevices/s:"
ln -s "$2" "$WINEPREFIX/dosdevices/t:"
ELECTRON_RUN_AS_NODE=1 timeout 150 wine "S:/Slop Factory.exe" T:/start-server-once.cjs \
  "Z:$HOME/data" 14973 >"$HOME/server.log" 2>&1 </dev/null
code=$?
wineserver -k
exit "$code"
RUN
if ! env -i PATH=/usr/sbin:/usr/bin:/sbin:/bin HOME="$work" LANG=C.UTF-8 WINEDEBUG=-all \
  WINEPREFIX="$work/wine" unshare -n bash "$work/run.sh" "$app" "$here"; then
  tail -20 "$work/server.log" >&2
  echo "The server did not start, or did not stop by itself." >&2
  exit 1
fi
grep -aE ' after [0-9.]+ s' "$work/server.log"

count=$(find "$cache" -type f | wc -l)
echo "Compile cache: $count files, $(du -sh "$cache" | cut -f1), in $(ls "$cache" | wc -l) folder(s)."
if [ "$count" -lt 300 ]; then
  echo "The compile cache is too small." >&2
  exit 1
fi
