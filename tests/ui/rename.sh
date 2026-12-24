#!/usr/bin/env bash
# Rename (F2) edits only the note's name: the note stays in its folder; a name with a path
# separator is refused (moving is drag and drop). Ctrl+N asks for the new note's name. Links to the
# note follow in other notes, in properties too, and a byte order mark stays in its file.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/.obsidian" "$TMP/Sub"
printf '# A\n' > "$TMP/Sub/A.md"
printf '\xef\xbb\xbf---\nup: "[[A]]"\n---\n[[A|x]]\r\n' > "$TMP/Links.md"
cat > "$TMP/s.script" <<'SCRIPT'
wait 900
key f2
wait 400
type B
key enter
wait 500
ws-tabs
key f2
wait 400
type Other/C
key enter
wait 400
key escape
wait 400
ws-tabs
key ctrl-n
wait 400
type Fresh
key enter
wait 500
ws-tabs
quit
SCRIPT
OUT=$(TEPHRA_SCRIPT="$TMP/s.script" timeout 30 target/release/tephra "$TMP/Sub/A.md" | grep -E "^TABS")
echo "$OUT"
WANT='TABS active=0 ["Sub/B.md"]
TABS active=0 ["Sub/B.md"]
TABS active=1 ["Sub/B.md", "Fresh.md"]'
[ "$OUT" = "$WANT" ] || { echo "ui-rename: expected:"; echo "$WANT"; exit 1; }
[ -f "$TMP/Sub/B.md" ] && [ ! -e "$TMP/Other" ] && [ -f "$TMP/Fresh.md" ] || { echo "ui-rename: files on disk"; ls -R "$TMP"; exit 1; }
cmp "$TMP/Links.md" <(printf '\xef\xbb\xbf---\nup: "[[B]]"\n---\n[[B|x]]\r\n') || { echo "ui-rename: links"; cat "$TMP/Links.md"; exit 1; }
echo "ui-rename: OK"
