#!/usr/bin/env bash
# The window's frame.
# - Back and Forward retrace what a tab showed, with the caret and view mode, and skip notes that
#   are gone; switching tabs is not part of it.
# - The header changes how the note is shown, and shows and hides the toolbar.
# - The search box finds notes and commands.
# - In a narrow window a sidebar opens over the note, and Esc or opening a note closes it. The
#   sidebars come back beside the note when there is room again.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/.obsidian"
printf 'to [[B]]\nmore text\n' > "$TMP/A.md"
printf '# Bee\n' > "$TMP/B.md"
printf '# Sea\n' > "$TMP/C.md"
printf '# Dee\n' > "$TMP/D.md"
fail() { echo "ui-layout: $1"; exit 1; }
run() { TEPHRA_SCRIPT="$TMP/s.script" timeout 40 target/release/tephra "$TMP" | grep -E "$1" || true; }

cat > "$TMP/s.script" <<SCRIPT
wait 700
resize 1300 800
ws-open A.md
wait 200
key ctrl-end
key alt-left
ws-tabs
ws-open B.md
wait 200
ws-open C.md
wait 200
ws-open D.md new
wait 200
ws-tabs
key alt-left
ws-tabs
key ctrl-shift-tab
clickk back:0
wait 200
ws-tabs
clickk mode:read
wait 200
key alt-left
wait 200
ws-tabs
state
key alt-right
wait 200
ws-tabs
ws-modes
clickk forward:0
wait 200
ws-tabs
ws-rename B.md|E.md
key alt-left
wait 200
ws-tabs
quit
SCRIPT
OUT=$(run '^(TABS|MODES|STATE)')
echo "$OUT"
WANT='TABS active=0 ["A.md"]
TABS active=1 ["C.md", "D.md"]
TABS active=1 ["C.md", "D.md"]
TABS active=0 ["B.md", "D.md"]
TABS active=0 ["A.md", "D.md"]
TABS active=0 ["B.md", "D.md"]
MODES *B.md:reading
TABS active=0 ["C.md", "D.md"]
TABS active=0 ["E.md", "D.md"]'
[ "$(grep -v '^STATE' <<<"$OUT")" = "$WANT" ] || { echo "expected:"; echo "$WANT"; fail "back and forward"; }
grep -qE '^STATE .*sel=([1-9][0-9]*)\.\.\1 ' <<<"$OUT" || fail "going back lost the caret"

rm -rf "$TMP/.tephra"
cat > "$TMP/s.script" <<SCRIPT
wait 700
resize 1300 800
ws-open A.md
wait 300
state
clickk toggle-toolbar
wait 300
state
clickk toggle-toolbar
wait 300
state
bounds note-menu:0
clickk search-box
wait 300
type split down
wait 300
key enter
wait 400
ws-panes
ws-right
ws-sides
resize 1000 800
wait 400
ws-sides
clickk toggle-right
wait 300
ws-sides
key escape
wait 200
ws-sides
resize 640 800
wait 400
ws-sides
clickk toggle-left
wait 300
ws-sides
${SHOT:+shot $SHOT}
clickk tree:C.md
wait 300
ws-sides
resize 1300 800
wait 400
ws-sides
quit
SCRIPT
OUT=$(run '^(BOUNDS|SIDES|PANES|CLICKK|STATE)')
echo "$OUT"
mapfile -t Y < <(sed -nE 's/^STATE .*caret_px=\([0-9]+,([0-9]+) .*/\1/p' <<<"$OUT")
[ "${#Y[@]}" = 3 ] && [ "${Y[1]}" -gt "${Y[0]}" ] && [ "${Y[2]}" = "${Y[0]}" ] || fail "the header's button did not show and hide the toolbar (caret y: ${Y[*]})"
grep -qE '^BOUNDS note-menu:0 [0-9]' <<<"$OUT" || fail "no note menu"
grep -q '"showToolbar": false' "$TMP/.tephra/plugins/editing-toolbar.json" || fail "the hidden toolbar was not saved"
grep -qF 'PANES ["A.md"] | *["A.md"]' <<<"$OUT" || fail "the search box did not run a command"
WANT='SIDES beside beside
SIDES beside hidden
SIDES beside over
SIDES beside hidden
SIDES hidden hidden
SIDES over hidden
SIDES hidden hidden
SIDES beside beside'
[ "$(grep '^SIDES' <<<"$OUT")" = "$WANT" ] || { echo "expected:"; echo "$WANT"; fail "sidebars"; }
echo "ui-layout: OK"
