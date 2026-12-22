#!/usr/bin/env bash
# Regression: while a sidebar was dragged, frames were drawn with text wrapped for the new width
# but the scroll position and image sizes of the old one. Every frame drawn at one width must show
# the same layout, and the paragraph on top must stay there from the first frame to the last.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
fail() { echo "ui-reflow: $1"; exit 1; }
mkdir -p "$TMP/.obsidian"
python3 - "$TMP" <<'PY'
import struct, sys, zlib
tmp = sys.argv[1]
def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
w, h = 1200, 460
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
png += chunk(b"IDAT", zlib.compress((b"\0" + b"\x40\x80\xc0" * w) * h)) + chunk(b"IEND", b"")
open(f"{tmp}/wide.png", "wb").write(png)
note, at = "# Long\n\n", []
for i in range(40):
    at.append(len(note))
    note += f"Paragraph {i} {'words that wrap onto more rows ' * 12}\n\n"
    if i % 5 == 2:
        note += "![[wide.png]]\n\n"
open(f"{tmp}/L.md", "w").write(note)
script = "wait 700\nresize 1000 800\nws-open L.md\nwait 900\nscroll 3000\nwait 400\n"
script += "".join(f"pos {o}\n" for o in at) + "mark %s/ready\nwait 100\n" % tmp
# below, the offset to watch replaces @
script += "watch @\ndrag 264 400 494 400\nwait 500\nwatched\ndrag 494 400 264 400\nwait 500\nwatched\nquit\n"
open(f"{tmp}/s.script", "w").write(script)
PY
run() { TEPHRA_SCRIPT="$1" timeout 40 target/release/tephra "$TMP" | grep -E '^(POS|WATCHED)' || true; }
sed 's/^watch @/quit/' "$TMP/s.script" > "$TMP/find.script"
run "$TMP/find.script" > "$TMP/pos"
# the paragraph across the top of the text, and one below an image further down
TOP=$(awk '$4 < 130 {o = $2} END {print o}' "$TMP/pos")
LOW=$(awk '$4 > 600 {print $2; exit}' "$TMP/pos")
[ -n "$TOP" ] && [ -n "$LOW" ] || fail "no paragraphs found: $(cat "$TMP/pos")"
for WHAT in top:$TOP low:$LOW; do
  rm -rf "$TMP/.tephra"
  sed "s/@/${WHAT#*:}/" "$TMP/s.script" > "$TMP/w.script"
  run "$TMP/w.script" | grep WATCHED > "$TMP/out"
  python3 - "$TMP/out" "${WHAT%:*}" <<'PY' || fail "${WHAT%:*} paragraph"
import collections, sys
ok = True
for line in open(sys.argv[1]):
    frames = [tuple(map(int, f.split(":"))) for f in line.split()[1:]]
    at = collections.defaultdict(set)
    for w, y in frames:
        at[w].add(y)
    split = {w: sorted(ys) for w, ys in at.items() if max(ys) - min(ys) > 2}
    ys = [y for _, y in frames]
    print(f"{sys.argv[2]}: {len(frames)} frames, {len(at)} widths, y {min(ys)}..{max(ys)}, drawn differently at one width: {split}")
    ok &= len(at) > 4 and not split
sys.exit(not ok)
PY
done
echo "ui-reflow: OK"
