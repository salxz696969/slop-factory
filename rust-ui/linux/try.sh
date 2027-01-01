#!/bin/bash
# Installs the packed program in a home folder of its own, starts it on a screen that nobody sees, and removes it again.
set -euo pipefail
packed=$(realpath "$1")
trial=$(mktemp -d)
export HOME=$trial/home XDG_DATA_HOME=$trial/home/.local/share LIBGL_ALWAYS_SOFTWARE=1
mkdir -p "$HOME"
tar -C "$trial" -xzf "$packed"
setup=$trial/slop-factory/slop-factory-setup
program=$XDG_DATA_HOME/slop-factory/slop-factory
entry=$XDG_DATA_HOME/applications/slop-factory.desktop
# The second time it takes the place of the first.
"$setup" --quiet
"$setup" --quiet
cmp "$setup" "$program"
test -L "$HOME/.local/bin/slop-factory" && grep -q "^Exec=\"$program\"$" "$entry"

export DISPLAY=:97
Xvfb "$DISPLAY" -screen 0 1440x900x24 > /dev/null 2>&1 &
screen=$!
sleep 2
"$program" --data-dir "$trial/data/userdata" --port 14093 &
runs=$!
trap 'kill "$runs" "$screen" 2>/dev/null || true' EXIT
for _ in $(seq 40); do
  sleep 0.5
  slop=$(find "$(dirname "$program")/cli" -name slop 2>/dev/null | head -1)
  if [ -n "$slop" ] && "$slop" --state-dir "$trial/data/window" state > "$trial/state" 2>&1; then break; fi
done
head -c 400 "$trial/state"
echo
grep -q '[{]' "$trial/state"
"$slop" --version
kill -0 "$runs"
kill "$runs"
wait "$runs" || true

"$program" uninstall --quiet
for gone in "$program" "$entry" "$HOME/.local/bin/slop-factory"; do
  if [ -e "$gone" ] || [ -L "$gone" ]; then echo "$gone is still there." >&2; exit 1; fi
done
rm -rf "$trial"
echo "It was installed, started and removed."
