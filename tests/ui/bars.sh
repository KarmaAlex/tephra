#!/usr/bin/env bash
# The popup at the selection, the + on an empty line, and the toolbar's overflow.
# - The popup appears for a selection made with the keyboard or the mouse, not while the mouse
#   button is down, never over the selected line, and Esc closes it until
#   something else is selected.
# - Its buttons, line styles and colours change the selected text, and it stays for the next one.
# - The + is on empty lines only, not in code; what it inserts goes where the caret is, also when
#   it is clicked right after a new line is made.
# - The toolbar stays on one line; what doesn't fit is in its last menu.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
fail() { echo "ui-bars: $1"; exit 1; }
printf 'word here\n\nlast line\n\n```\ncode\n\n```\n' > "$TMP/n.md"
cat > "$TMP/s.script" <<SCRIPT
wait 800
resize 1200 900
wait 300
key ctrl-home
wait 500
shown popup insert
key shift-ctrl-right
wait 500
shown popup insert
bounds popup
state
${SHOT:+shot $SHOT/bars-popup.png}
clickk popup:toggle-bold
wait 500
state
shown popup
clickk popup:toggle-bold
wait 400
clickk popup-menu:style
wait 400
key down 2
key enter
wait 500
state
key escape
wait 300
shown popup
key shift-right
wait 500
shown popup
key ctrl-home
wait 300
shown popup
key shift-ctrl-right
wait 500
shown popup
key ctrl-home
key down
wait 300
shown popup insert
${SHOT:+shot $SHOT/bars-insert.png}
key ctrl-end
key up 2
wait 400
state
shown insert
# with the mouse
drag 400 122 520 122
wait 500
shown popup
quit
SCRIPT
run() { TEPHRA_SCRIPT="$TMP/s.script" timeout 40 target/release/tephra "$TMP/n.md" | grep -E "$1" || true; }
OUT=$(run '^(STATE|SHOWN|BOUNDS|CLICKK)'); echo "$OUT"
WANT='SHOWN none
SHOWN popup
SHOWN popup
SHOWN none
SHOWN none
SHOWN none
SHOWN popup
SHOWN insert
SHOWN none
SHOWN popup'
[ "$(grep '^SHOWN' <<<"$OUT")" = "$WANT" ] || { echo "expected:"; echo "$WANT"; fail "when the bars are shown"; }
read -r _ _ _ TOP _ H <<<"$(grep '^BOUNDS' <<<"$OUT")"
LINE=$(sed -nE '0,/^STATE/s/^STATE .*caret_px=\([0-9]+,([0-9]+) .*/\1/p' <<<"$OUT")
[ "$TOP" -gt "$((LINE + 15))" ] || [ "$((TOP + H))" -lt "$LINE" ] || fail "the popup covers the selected line"
grep -qF '**word' <<<"$OUT" || fail "the popup's bold"
grep -qF 'text="# word' <<<"$OUT" || fail "the popup's line style"

printf 'word here\n' > "$TMP/n.md"
cat > "$TMP/s.script" <<SCRIPT
wait 800
resize 1200 900
wait 300
key ctrl-end
key enter
clickk insert
wait 400
key down
key enter
wait 600
key ctrl-s
wait 600
clickk toggle-toolbar
wait 400
bounds toolbar
shown tb:toggle-bold tb:insert-link tb-menu:more
resize 620 900
wait 500
bounds toolbar
shown tb:toggle-bold tb:insert-link tb-menu:more
${SHOT:+shot $SHOT/bars-narrow.png}
quit
SCRIPT
OUT=$(run '^(STATE|SHOWN|BOUNDS|CLICKK)'); echo "$OUT"
grep -q CLICKK <<<"$OUT" && fail "an element wasn't on screen"
[ "$(head -1 "$TMP/n.md")" = "word here" ] && [ "$(grep -c '^|' "$TMP/n.md")" -ge 2 ] || fail "the + did not insert a table: $(cat "$TMP/n.md")"
mapfile -t H < <(awk '/^BOUNDS toolbar/{print $6}' <<<"$OUT")
[ "${H[0]}" = "${H[1]}" ] || fail "the toolbar wraps: ${H[*]}"
[ "$(grep '^SHOWN' <<<"$OUT")" = $'SHOWN tb:toggle-bold tb:insert-link tb-menu:more\nSHOWN tb:toggle-bold tb-menu:more' ] || fail "the toolbar's overflow"
echo "ui-bars: OK"
