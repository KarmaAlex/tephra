#!/usr/bin/env bash
# Note composer: merge a note into another (links follow, properties are combined, the source goes
# to the trash), then extract a selection into a new note (a link replaces it) and a whole note into
# one that exists.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
# a trash folder of its own
export XDG_DATA_HOME="$TMP/.data"
mkdir -p "$TMP/.obsidian" "$TMP/.tephra/plugins" "$TMP/sub"
echo '{"confirmMerge": false}' > "$TMP/.tephra/plugins/note-composer.json"
printf -- '---\ntags: [x, y]\nup: "[[Src]]"\n---\n# Src\nsrc body [[Src#Src]]\n' > "$TMP/sub/Src.md"
printf -- '---\ntags:\n  - y\n---\ndst\n' > "$TMP/Dst.md"
printf -- '---\ntags: [z]\n---\nall of it' > "$TMP/Whole.md"
printf 'see [[Src]] and [[Src#Src|it]]\n' > "$TMP/Other.md"
cat > "$TMP/s.script" <<'SCRIPT'
wait 800
key ctrl-p
type merge current file
key enter
wait 300
type dst
key enter
wait 600
ws-tabs
find dst
key shift-end
key ctrl-p
type extract current selection
key enter
wait 300
type Part
key enter
wait 1500
ws-tree
key ctrl-o
type whole
key enter
wait 500
key ctrl-home
key ctrl-a
key ctrl-p
type extract current selection
key enter
wait 300
type part
key enter
wait 1500
quit
SCRIPT
OUT=$(TEPHRA_SCRIPT="$TMP/s.script" timeout 30 target/release/tephra "$TMP/sub/Src.md" | grep -E "^(TABS|TREE|STATUS)")
echo "$OUT"
fail() { echo "ui-composer: $1"; exit 1; }
grep -qF 'TABS active=0 ["Dst.md"]' <<<"$OUT" || fail "merged-into note not opened"
[ ! -e "$TMP/sub/Src.md" ] || fail "source not removed"
[ "$(cat "$TMP/Other.md")" = 'see [[Dst]] and [[Dst#Src|it]]' ] || fail "links: $(cat "$TMP/Other.md")"
[ "$(cat "$TMP/Part.md")" = $'---\ntags: [z]\n---\ndst\n\nall of it' ] || fail "extracted note: $(cat "$TMP/Part.md" 2>&1)"
[ "$(cat "$TMP/Whole.md")" = '[[Part]]' ] || fail "note extracted from: $(cat "$TMP/Whole.md")"
[ "$(cat "$TMP/Dst.md")" = $'---\ntags:\n  - y\n  - x\nup: "[[Dst]]"\n---\n[[Part]]\n\n# Src\nsrc body [[Dst#Src]]' ] || fail "merged note: $(cat "$TMP/Dst.md")"
echo "ui-composer: OK"
