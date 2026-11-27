#!/usr/bin/env bash
# Algorithm line numbers must stay on one line past 9 and the statement column must stay
# aligned: 12 statements in one [!algorithm] callout, every number cell and content cell probed
# with `bounds` (crates/app/src/script.rs) and checked. Synthetic note in a temporary vault.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
{
    printf '# T\n> [!algorithm] A\n'
    for i in $(seq 1 12); do printf '> \\STATE step %d\n' "$i"; done
} > "$TMP/n.md"
{
    echo "wait 1200"
    echo "resize 1000 1400"
    echo "wait 600"
    for i in $(seq 0 11); do
        echo "bounds alg-num-$i"
        echo "bounds alg-content-$i"
    done
    echo "quit"
} > "$TMP/p.script"
OUT=$(TEPHRA_SCRIPT="$TMP/p.script" timeout 60 target/release/tephra "$TMP/n.md" | grep -E "BOUNDS")
echo "$OUT"
python3 - "$OUT" <<'PY'
import re, sys
out = sys.argv[1]
nums, contents = {}, {}
for m in re.finditer(r"BOUNDS (alg-(?:num|content)-\d+) (none|([\d.]+) ([\d.]+) ([\d.]+) ([\d.]+))", out):
    key = m.group(1)
    if m.group(2) == "none":
        raise SystemExit(f"ui-alglines: FAILED, {key} not rendered (off screen?)")
    x, y, w, h = map(float, m.groups()[2:])
    (nums if key.startswith("alg-num") else contents)[key] = (x, y, w, h)
assert len(nums) == 12 and len(contents) == 12, f"expected 12 rows, got {len(nums)} nums, {len(contents)} contents"
xs = {round(v[0], 1) for v in nums.values()}
ws = {round(v[2], 1) for v in nums.values()}
hs = {round(v[3], 1) for v in nums.values()}
cxs = {round(v[0], 1) for v in contents.values()}
chs = [v[3] for v in contents.values()]
assert len(xs) == 1, f"number column x not aligned: {xs}"
assert len(ws) == 1, f"number column widths differ: {ws}"
assert len(hs) == 1, f"number cells have different heights (a number wrapped to two lines): {hs}"
assert max(hs) <= min(chs) + 2, f"number cell taller than its line: {hs} vs content {chs}"
assert len(cxs) == 1, f"statement column x not aligned: {cxs}"
ys = sorted(v[1] for v in nums.values())
assert all(b > a for a, b in zip(ys, ys[1:])), "rows not in order"
print("ui-alglines: OK")
PY
