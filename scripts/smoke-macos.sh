#!/bin/bash
# Launch a built Perch.app with a saved split layout whose pages cannot load,
# summon it, and check it is still running. Replaces any saved Perch layout, so
# it only runs in CI.
set -euo pipefail
[ "${CI:-}" = "true" ] || { echo "CI only: this overwrites the saved layout" >&2; exit 2; }

app="$1"
data="$HOME/Library/Application Support/now.kova.perch"
mkdir -p "$data" smoke
# Port 1 refuses connections, so neither pane ever commits a page.
echo '{"version":1,"urls":["http://127.0.0.1:1/a","http://127.0.0.1:1/b"],"left":0,"right":1,"ratio":65}' > "$data/workspace-v1.json"

"$app/Contents/MacOS/perch" > smoke/perch.log 2>&1 &
pid=$!
alive() {
  kill -0 "$pid" 2>/dev/null && return
  echo "::error::Perch exited $1"
  cat smoke/perch.log
  exit 1
}
sleep 5
alive "after launch"

osascript -e 'tell application "System Events" to keystroke "b" using {command down, shift down}' || echo "::warning::could not send the summon shortcut"
sleep 6
screencapture -x smoke/summoned.png || true
alive "after summon"

cat smoke/perch.log
kill "$pid"
echo "Perch stayed up"
