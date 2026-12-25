#!/usr/bin/env bash
# Runs a command where no real agent can start (Linux, as root): no network apart from this
# computer, no variables of the session around it, the real `claude` covered by the stand-in, and an
# empty home. npm does not try again, because it would wait long for nothing. For the cloud, where a login shell can put the real program before the stand-in.
#   trial/compare/sandbox.sh node trial/compare/run.mjs
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
export SANDBOX_STANDINS=$here/../../rust/standins
exec env -i PATH="$PATH" SANDBOX_STANDINS="$SANDBOX_STANDINS" COMPARE_ROOT="${COMPARE_ROOT:-}" \
  COMPARE_WITH="${COMPARE_WITH:-}" COMPARE_WORKERS="${COMPARE_WORKERS:-}" ELECTRON_APP="${ELECTRON_APP:-}" \
  PLAYWRIGHT_BROWSERS_PATH="${PLAYWRIGHT_BROWSERS_PATH:-}" LANG=C.UTF-8 NPM_CONFIG_FETCH_RETRIES=0 \
  unshare --mount --net bash -c '
    python3 - <<P
import fcntl, socket, struct
s = socket.socket()
fcntl.ioctl(s, 0x8914, struct.pack("16sH14x", b"lo", 0x49))  # lo up
P
    for real in $(which -a claude codex 2>/dev/null) /opt/claude-code/bin/claude; do
      real=$(readlink -f "$real"); [ -f "$real" ] || continue
      case "$real" in *codex*) name=codex ;; *) name=claude ;; esac
      stub=$(mktemp); printf "#!/bin/sh\nexec node %s/%s.mjs \"\$@\"\n" "$SANDBOX_STANDINS" "$name" > "$stub"
      chmod 755 "$stub"; mount --bind "$stub" "$real"
    done
    export HOME=$(mktemp -d); chmod 755 "$HOME"
    for private in /root/.claude /root/.codex /home/claude; do
      [ -d "$private" ] && mount -t tmpfs none "$private"
    done
    [ -f /root/.claude.json ] && mount --bind /dev/null /root/.claude.json
    [ "$(claude --version)" = "$(node "$SANDBOX_STANDINS/claude.mjs" --version)" ] || { echo "the real claude is still there"; exit 1; }
    if timeout 3 bash -c "exec 3<>/dev/tcp/1.1.1.1/443" 2>/dev/null; then echo "there is still a network"; exit 1; fi
    exec "$@"' sandbox "$@"
