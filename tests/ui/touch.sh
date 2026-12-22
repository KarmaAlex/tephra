#!/usr/bin/env bash
# Touch: a swipe scrolls the note without selecting, unless it goes sideways; a finger resting on a
# file highlights it; a tap places the caret, a long press moves it
# there; one finger pans the graph, two fingers zoom it, and a tap opens a node; a finger drags
# column dividers; only one context menu is open at a time.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/.obsidian" "$TMP/.tephra"
{ echo '[[B]]'; echo; for i in $(seq 1 150); do printf 'line %s of the note\n\n' "$i"; done; } > "$TMP/A.md"
printf '[[A]]\n' > "$TMP/B.md"
printf 'start\n\n```horizontal\nleft\n---\nright\n```\n\nend\n' > "$TMP/C.md"
cat > "$TMP/s.script" <<'SCRIPT'
wait 800
click 700 300
state
ws-scroll
swipe 700 600 700 300
wait 1500
ws-scroll
state
swipe 500 400 800 410
wait 600
ws-scroll
press tree:B.md
hovered tree:B.md
wait 200
hovered tree:B.md
lift
hovered tree:B.md
press tree:A.md
pointer tree:B.md
lift
pointer tree:A.md
wait 200
ws-open A.md
wait 200
touch 700 400
wait 200
state
touch 700 250 800
wait 300
state
key escape
key ctrl-g
waitgraph
graph-view
swipe 500 700 600 740
graph-view
pinch 700 450 100 300
graph-view
pinch 700 450 300 100
graph-view
ws-tabs
graph-touch B.md
wait 400
ws-tabs
quit
SCRIPT
OUT=$(TEPHRA_SCRIPT="$TMP/s.script" timeout 40 target/release/tephra "$TMP/A.md" | grep -E "^(STATE|SCROLL|HOVERED|POINTER|GRAPH-VIEW|TABS)")
echo "$OUT"
fail() { echo "ui-touch: $1"; exit 1; }
nth() { grep "^$1" <<<"$OUT" | sed -n "$2p"; }
sel() { nth STATE "$1" | grep -o 'sel=[0-9.]*'; }
scale() { nth GRAPH-VIEW "$1" | sed 's/.*scale=\([0-9.]*\).*/\1/'; }
[ "$(nth SCROLL 1)" = "SCROLL 0" ] || fail "starts at the top"
[ "$(nth SCROLL 2 | cut -d' ' -f2)" -ge 250 ] || fail "a swipe scrolls"
[ "$(nth SCROLL 2)" = "$(nth SCROLL 3)" ] || fail "a sideways swipe does not scroll the note"
[ "$(nth HOVERED 1)$(nth HOVERED 2)$(nth HOVERED 3)" = "HOVERED tree:B.md falseHOVERED tree:B.md trueHOVERED tree:B.md false" ] || fail "a resting finger highlights a row until it lifts"
[ "$(nth POINTER 2)" = "POINTER tree:A.md false" ] || fail "a tap does not leave the pointer behind (tooltips would show there)"
[ "$(sel 1)" = "$(sel 2)" ] || fail "a swipe leaves the selection alone"
[ "$(sel 2)" != "$(sel 3)" ] || fail "a tap places the caret"
[ "$(sel 3)" != "$(sel 4)" ] || fail "a long press moves the caret"
[ "$(scale 1)" = "$(scale 2)" ] && [ "$(nth GRAPH-VIEW 1)" != "$(nth GRAPH-VIEW 2)" ] || fail "one finger pans the graph"
awk -v a="$(scale 2)" -v b="$(scale 3)" 'BEGIN { exit !(b / a > 2.8 && b / a < 3.2) }' || fail "spreading two fingers to three times the distance zooms in three times"
awk -v a="$(scale 2)" -v b="$(scale 4)" 'BEGIN { exit !(b / a > 0.95 && b / a < 1.05) }' || fail "pinching back returns to the first scale"
grep -qF 'TABS active=1 ["A.md", "view:graph:graph"]' <<<"$OUT" || fail "panning and zooming open nothing"
grep -qF 'TABS active=1 ["A.md", "B.md"]' <<<"$OUT" || fail "tapping a node opens it"

# "Rename…" in the menu of B.md, first while it is open, then after another file's menu
# took its place and closed
hold() { printf 'press tree:%s\nwait 800\nlift\nwait 300\n' "$1"; }
cat > "$TMP/s.script" <<SCRIPT
wait 800
$(hold B.md)
clickk tree:B.md 45 110
wait 400
dialog
key escape
wait 400
$(hold B.md)
$(hold C.md)
key escape
wait 300
clickk tree:B.md 45 110
wait 400
dialog
quit
SCRIPT
OUT=$(TEPHRA_NO_WORKSPACE=1 TEPHRA_SCRIPT="$TMP/s.script" timeout 30 target/release/tephra "$TMP/A.md" | grep '^DIALOG' | tr '\n' ' ')
echo "$OUT"
[ "$OUT" = "DIALOG true DIALOG false " ] || fail "a long press replaces the menu that was open"

echo '{"enabled": ["horizontal-blocks"], "known": ["horizontal-blocks"]}' > "$TMP/.tephra/plugins.json"
run() { printf "$1" > "$TMP/c.script"; TEPHRA_NO_WORKSPACE=1 TEPHRA_SCRIPT="$TMP/c.script" timeout 30 target/release/tephra "$TMP/C.md" | grep BOUNDS; }
read -r _ _ X Y W H <<<"$(run 'wait 1000\nbounds hblock-divider:0\nquit\n')"
X=$((X + W / 2)) Y=$((Y + H / 2))
W=($(run "wait 1000\nbounds hblock-col:0\nswipe $X $Y $((X + 100)) $Y\nwait 300\nbounds hblock-col:0\nquit\n" | cut -d' ' -f5))
echo "column ${W[0]} -> ${W[1]}"
[ $((W[1] - W[0])) -ge 90 ] || fail "a finger drags a column divider"
echo "ui-touch: OK"
