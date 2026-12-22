#!/usr/bin/env bash
# Regression: block heights measured in a very narrow pane (one letter per row) still chose the
# visible blocks after the window got wider, so the pane stayed blank below the first few.
# Also: a new width keeps the same paragraph at the top of the view.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
fail() { echo "ui-resize: $1"; exit 1; }
printf 'start\n' > "$TMP/A.md"
python3 - "$TMP" <<'PY'
import sys
tmp = sys.argv[1]
words = "words that wrap onto more rows as the pane gets narrower "
note = "# Title\n\n"
offsets = [0]
for i in range(24):
    offsets.append(len(note))
    if i % 4 == 1:
        note += f"## Heading {i}\n\n"
    elif i % 4 == 2:
        note += f"> [!note] Callout {i}\n> {words * 2}\n\n"
    elif i % 4 == 3:
        note += f"Formula {i}: $a^2 + b^2$ {words}\n\n$$\nx_{{{i}}}\n$$\n\n"
    else:
        note += f"Paragraph {i} {words * 6}\n\n"
open(f"{tmp}/N.md", "w").write(note)
pos = "".join(f"pos {o}\n" for o in offsets)
script = "wait 500\nresize 420 820\nwait 300\nws-open N.md\nwait 700\n"
script += "resize 820 820\nwait 700\n" + pos + "ws-scroll\n"
script += "scroll 1500\nwait 300\n" + pos + "ws-scroll\n"
script += "resize 420 820\nwait 700\n" + pos + "ws-scroll\n"
script += "resize 820 820\nwait 700\n" + pos + "ws-scroll\nstate\nquit\n"
open(f"{tmp}/s.script", "w").write(script)
PY
TEPHRA_SCRIPT="$TMP/s.script" timeout 40 target/release/tephra "$TMP/A.md" | grep -E "^(POS|SCROLL|STATE)" > "$TMP/out" || fail "no output"
grep -E "^(SCROLL|STATE)" "$TMP/out"
python3 - "$TMP/out" <<'PY' || fail "see above"
import sys
steps, drawn = [], {}
for line in open(sys.argv[1]):
    f = line.split()
    if f[0] == "POS":
        drawn[int(f[1])] = int(f[3])
    elif f[0] == "SCROLL":
        steps.append((drawn, int(f[1])))
        drawn = {}
wide, scrolled, narrow, back = steps
def check(ok, message):
    if not ok:
        print(message)
        sys.exit(1)
# blocks are drawn past the bottom of the 820 px high window (in the narrow pane one block can
# be taller than that, so it is left out)
for name, (ys, _) in (("wider", wide), ("scrolled", scrolled), ("wider again", back)):
    check(ys and max(ys.values()) > 820, f"{name}: nothing drawn below y={max(ys.values(), default=None)}")
# the first line's centre at scroll 0 is a little below the top of the view
top = wide[0][0]
def top_block(ys):
    return max((o for o, y in ys.items() if y <= top), default=None)
check(scrolled[1] == 1500, f"scrolled to {scrolled[1]}, not 1500")
check(top_block(narrow[0]) == top_block(scrolled[0]), f"narrow: block {top_block(narrow[0])} on top, was {top_block(scrolled[0])}")
check(abs(back[1] - scrolled[1]) <= 5, f"scroll position went from {scrolled[1]} to {back[1]} after 820 -> 420 -> 820")
PY
echo "ui-resize: OK"
