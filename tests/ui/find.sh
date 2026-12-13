#!/usr/bin/env bash
# Find in the current note: Ctrl+F opens the bar, typing selects the first match after the
# caret, Enter / Shift+Enter step through the matches (wrapping), Escape closes the bar and
# leaves the last match selected; the command palette has the command too. Alt+C / Alt+W /
# Alt+R toggle match case, whole word and regex.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/.obsidian"
printf 'one Cat\n\ntwo cat\n\nthree CAT\n' > "$TMP/A.md"
cat > "$TMP/s.script" <<SCRIPT
wait 900
key ctrl-f
type cat
wait 200
state
key enter
state
key enter
key enter
state
key shift-enter
state
key escape
type X
state
key ctrl-p
type find in current note
key enter
wait 300
type three
key escape
state
quit
SCRIPT
OUT=$(TEPHRA_SCRIPT="$TMP/s.script" timeout 30 target/release/tephra "$TMP/A.md" | grep -E "^STATE" | sed -E 's/ line=.*//')
echo "$OUT"
WANT='STATE sel=4..7
STATE sel=13..16
STATE sel=4..7
STATE sel=24..27
STATE sel=25..25
STATE sel=18..23'
[ "$OUT" = "$WANT" ] || { echo "ui-find: expected:"; echo "$WANT"; exit 1; }

printf 'concat Cat\ncat c4t\n' > "$TMP/B.md"
cat > "$TMP/o.script" <<SCRIPT
wait 900
key ctrl-f
type cat
wait 200
state
key alt-c
wait 100
state
key alt-w
key alt-c
wait 100
state
key ctrl-a
type c.t
key alt-w
key alt-r
wait 100
key enter
key enter
key enter
state
key ctrl-a
type c(
wait 100
state
key alt-r
wait 100
state
key escape
quit
SCRIPT
OUT=$(TEPHRA_SCRIPT="$TMP/o.script" timeout 30 target/release/tephra "$TMP/B.md" | grep -E "^STATE" | sed -E 's/ line=.*//')
echo "$OUT"
# each change selects the first match at or after the selection: case-sensitive "cat" keeps
# the one in "concat"; whole word + case leaves only line 2's "cat", and stays there with case
# off; regex c.t from there steps cat -> c4t -> concat -> Cat; "c(" is an invalid regex and
# then a literal with no match, so the selection (from "c") stays
WANT='STATE sel=3..6
STATE sel=3..6
STATE sel=11..14
STATE sel=7..10
STATE sel=7..8
STATE sel=7..8'
[ "$OUT" = "$WANT" ] || { echo "ui-find options: expected:"; echo "$WANT"; exit 1; }
echo "ui-find: OK"
