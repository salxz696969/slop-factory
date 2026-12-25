#!/bin/bash
# Runs a command in a room of its own in the cloud sandbox, so that no server started for a test can
# reach the real agents or the sign-in of the sandbox:
#   clean-room.sh <work folder> <command...>
# A changed PATH is not enough: the servers ask a login shell for it, and that shell puts the real
# `claude` first. So the real program is covered by the stand-in, the home folder is empty, there
# is no proxy, and the names of the agents' services lead nowhere.
set -eu
work=$1; shift
repo=$(cd "$(dirname "$0")/../.." && pwd)
node=$(command -v node)
real=$(readlink -f "$(command -v claude || echo /opt/node22/bin/claude)")
mkdir -p "$work/home" "$work/agents"
for agent in claude codex; do
  printf '#!/bin/sh\nexec %s %s/rust/standins/%s.mjs "$@"\n' "$node" "$repo" "$agent" > "$work/agents/$agent"
  chmod +x "$work/agents/$agent"
done
export WORK="$work" REAL="$real" NODE_DIR="$(dirname "$node")"
exec unshare --mount --propagation private -- bash -c '
  set -eu
  [ -e "$REAL" ] && mount --bind "$WORK/agents/claude" "$REAL"
  mkdir -p "$WORK/empty" && mount --bind "$WORK/empty" /root/.claude
  names="api.anthropic.com console.anthropic.com platform.claude.com claude.ai api.openai.com chatgpt.com auth.openai.com"
  # The first line for a name wins, so the lines that are there already go.
  { grep -vwF "$(tr " " "\n" <<< "$names")" /etc/hosts; for name in $names; do echo "0.0.0.0 $name"; done; } > "$WORK/hosts"
  mount --bind "$WORK/hosts" /etc/hosts
  room=(env -i HOME="$WORK/home" TERM=xterm LANG=C.UTF-8 DISPLAY="${DISPLAY:-}" SHELL=/bin/bash
    CARGO_HOME=/root/.cargo RUSTUP_HOME=/root/.rustup CARGO_NET_OFFLINE=true
    PATH="$WORK/agents:$NODE_DIR:/root/.cargo/bin:/usr/bin:/bin")
  for agent in claude codex; do
    for found in $("${room[@]}" bash -lc "type -ap $agent") $("${room[@]}" bash -c "type -ap $agent"); do
      if ! grep -q "rust/standins/$agent.mjs" "$found"; then
        echo "clean-room: $found is not the stand-in, so nothing was started." >&2; exit 1
      fi
    done
  done
  if "${room[@]}" curl -s -m 5 -o /dev/null https://api.anthropic.com/; then
    echo "clean-room: the service of the agents can be reached, so nothing was started." >&2; exit 1
  fi
  exec "${room[@]}" "$@"
' clean-room "$@"
