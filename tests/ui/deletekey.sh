#!/usr/bin/env bash
# Delete with a note selected in the file list asks to move that note to the trash; in the
# editor, Delete stays a text key. (The dialog is cancelled: nothing goes to the real trash.)
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/.obsidian"
printf 'abc\n' > "$TMP/A.md"
printf 'xyz\n' > "$TMP/B.md"
cat > "$TMP/s.script" <<'SCRIPT'
wait 900
key ctrl-home
key delete
wait 300
dialog
state
clickk tree:B.md
wait 400
key delete
wait 400
dialog
key escape
wait 400
dialog
ws-tabs
quit
SCRIPT
OUT=$(TEPHRA_SCRIPT="$TMP/s.script" timeout 30 target/release/tephra "$TMP/A.md" | grep -E "^(DIALOG|TABS|STATE|CLICKK)" | sed -E 's/ line=.*text=/ /')
echo "$OUT"
WANT='DIALOG false
STATE sel=0..0 "|bc"
DIALOG true
DIALOG false
TABS active=0 ["B.md"]'
[ "$OUT" = "$WANT" ] || { echo "ui-deletekey: expected:"; echo "$WANT"; exit 1; }
[ -f "$TMP/B.md" ] || { echo "ui-deletekey: cancelled delete removed the note"; exit 1; }
echo "ui-deletekey: OK"
