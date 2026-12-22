#!/usr/bin/env bash
# External changes while the app runs: a new note makes a link resolve, and an external rewrite
# of the open note reloads it. Needs a display.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP" "$TMP.ready" "$TMP.script"' EXIT
mkdir -p "$TMP/.obsidian"
printf '[[b]]\n' > "$TMP/a.md"
cat > "$TMP.script" <<SCRIPT
ws-resolve b
mark $TMP.ready
waittext modificato altrove
ws-resolve b
key ctrl-home
state
quit
SCRIPT
TEPHRA_SCRIPT="$TMP.script" timeout 30 target/release/tephra "$TMP/a.md" > "$TMP/out.txt" &
APP=$!
timeout 20 sh -c 'until [ -e "$0" ]; do sleep 0.05; done' "$TMP.ready" || { echo "watcher: the app did not start"; exit 1; }
printf 'nuova\n' > "$TMP/b.md"                                   # another device adds b.md
printf '[[b]] modificato altrove\n' > "$TMP/a.tmp" && mv "$TMP/a.tmp" "$TMP/a.md"   # and rewrites a.md (atomic, like Syncthing)
wait $APP || { echo "watcher: external rewrite should reload the open note"; exit 1; }
grep -E "RESOLVE|STATE" "$TMP/out.txt"
grep -q 'RESOLVE b -> None' "$TMP/out.txt" || { echo "watcher: b should start unresolved"; exit 1; }
grep -q 'RESOLVE b -> Some("b.md")' "$TMP/out.txt" || { echo "watcher: b.md created externally should resolve"; exit 1; }
grep -q 'modificato altrove' "$TMP/out.txt" || { echo "watcher: external rewrite should reload the open note"; exit 1; }
echo "ui-watcher: OK"
