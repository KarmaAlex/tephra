#!/usr/bin/env bash
# The sidebars' widths: dragging an edge changes one, within limits that leave room for the note;
# a double-click and commands do so too; both are remembered, also when a narrow window shows less.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/.obsidian"
printf '# Bee\n\ntext [[C]]\n' > "$TMP/B.md"
printf '# Sea\n' > "$TMP/C.md"
fail() { echo "ui-sidebars: $1"; exit 1; }
run() { TEPHRA_SCRIPT="$TMP/s.script" timeout 40 target/release/tephra "$TMP" | grep -E '^(BOUNDS|SIDES|SHOWN)' || true; }
# where the edges are: x of the left one, width of the right sidebar
edges() { awk -v w="$1" '/^BOUNDS resize-left/ {printf "%s%d", (n++ ? " " : ""), $3 + 2} /^BOUNDS resize-right/ {printf " %d", w - $3 - 2} END {print ""}' <<<"$OUT"; }
AT=$'wait 250\nbounds resize-left\nbounds resize-right'

cat > "$TMP/s.script" <<SCRIPT
wait 700
resize 1400 800
ws-open B.md
wait 300
ws-right
$AT
drag 264 400 344 400
$AT
drag 1100 400 1000 420
$AT
drag 344 400 20 400
$AT
drag 1000 400 1395 400
$AT
drag 220 400 1300 400
$AT
click 562 400 2
$AT
drag 264 400 1300 400
quit
SCRIPT
OUT=$(run); echo "$OUT"
GOT=$(edges 1400)
[ "$GOT" = "264 300 344 300 344 400 220 400 220 220 560 220 264 220" ] || fail "dragging gave: $GOT"
grep -q '"leftWidth": 560' "$TMP/.tephra/workspace.json" || fail "the width was not saved"

# remembered; a window with less room shows less of it and gives it back later
cat > "$TMP/s.script" <<SCRIPT
wait 700
resize 1400 800
$AT
resize 900 800
wait 250
bounds resize-left
resize 640 800
wait 250
clickk toggle-left
$AT
resize 1400 800
$AT
key ctrl-p
wait 300
type reset sidebar
wait 300
key enter
$AT
key ctrl-p
wait 300
type narrow right
wait 300
key enter
$AT
quit
SCRIPT
OUT=$(run); echo "$OUT"
grep -v '^BOUNDS resize-right' <<<"$OUT" | awk '/resize-left/ {print $3 + 2}' | paste -sd' ' | tee "$TMP/left"
[ "$(cat "$TMP/left")" = "560 500 560 560 264 264" ] || fail "the left width"
grep '^BOUNDS resize-right' <<<"$OUT" | tail -1 | awk '{exit !(1400 - $3 - 2 == 280)}' || fail "the command did not narrow the right sidebar"

# text that wraps anew while an edge moves: the same paragraph stays on top, the rest is drawn
python3 - "$TMP" <<'PY'
import sys
tmp = sys.argv[1]
note, offsets = "# Long\n\n", []
for i in range(60):
    offsets.append(len(note))
    note += f"Paragraph {i} {'words that wrap onto more rows ' * 12}\n\n"
open(f"{tmp}/L.md", "w").write(note)
pos = "".join(f"pos {o}\n" for o in offsets)
script = "wait 700\nresize 900 800\nws-open L.md\nwait 400\nscroll 2500\nwait 300\n" + pos + "ws-scroll\n"
for a, b in ((264, 494), (494, 264)):
    script += f"drag {a} 400 {b} 400\nwait 600\n" + pos + "ws-scroll\n"
open(f"{tmp}/s.script", "w").write(script + "quit\n")
PY
sed -i 's/"leftWidth": [0-9]*/"leftWidth": 264/; s/"rightSidebar": true/"rightSidebar": false/' "$TMP/.tephra/workspace.json"
TEPHRA_SCRIPT="$TMP/s.script" timeout 40 target/release/tephra "$TMP" | grep -E '^(POS|SCROLL)' > "$TMP/out" || fail "no output"
grep SCROLL "$TMP/out"
python3 - "$TMP/out" <<'PY' || fail "see above"
import sys
steps, drawn = [], {}
for line in open(sys.argv[1]):
    f = line.split()
    if f[0] == "POS":
        drawn[int(f[1])] = int(f[3])
    else:
        steps.append((drawn, int(f[1])))
        drawn = {}
# the paragraph on top starts above the text area, which begins below the header
top = [max(o for o, y in ys.items() if y < 125) for ys, _ in steps]
low = [max(ys.values()) for ys, _ in steps]
print("on top:", top, "drawn down to:", low)
sys.exit(not (len(set(top)) == 1 and min(low) > 800 and steps[1][1] > steps[0][1] + 200 and abs(steps[2][1] - steps[0][1]) <= 5))
PY
echo "ui-sidebars: OK"
