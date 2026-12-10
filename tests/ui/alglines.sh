#!/usr/bin/env bash
# One [!algorithm] callout exercising most constructs (IO statements, procedure, if/elsif/else,
# forall, while, repeat/until, break/continue, \CALL, comments, font spans, \\ break, math) with
# 20+ numbered lines: every number cell must stay on one line and aligned (checked via the
# `bounds` probes the renderer exposes), and the statement column must indent per depth.
# Synthetic note in a temporary vault; run with a display. For a visual check, add a `shot <png>`
# line to the script (tools/winshot).
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
cat > "$TMP/n.md" <<'NOTE'
# T
> [!algorithm] Sorting
> \REQUIRE $n \ge 0$
> \INPUT $A$: array
> \OUTPUT sorted $A$
> \PROCEDURE{QuickSort}{$A$}
> \IF{$|A| \le 1$}
>   \RETURN $A$
> \ENDIF
> \STATE $p \gets A[0]$ \COMMENT{pivot}
> \STATE $L, R \gets [], []$
> \FORALL{$x \in A[1..]$}
>   \IF{$x < p$}
>     \STATE $L \gets L + [x]$
>   \ELSIF{$x = p$}
>     \CONTINUE
>   \ELSE
>     \STATE $R \gets R + [x]$
>   \ENDIF
> \ENDFOR
> \WHILE{$i < n$}
>   \STATE $i \gets i + 1$
> \ENDWHILE
> \REPEAT
>   \IF{$i > n$ \OR $done$}
>     \BREAK
>   \ENDIF
> \UNTIL{$i \ge n$}
> \STATE \CALL{Partition}{$A, p$} when $m$ \TO k
> \STATE \textbf{bold} \texttt{mono} \textsc{sc} \large{big} \textit{it} \\ next line
> \RETURN \CALL{QuickSort}{$L$} + [p] + \CALL{QuickSort}{$R$}
> \ENDPROCEDURE
> \STATE a statement much longer than the column is wide, which has to wrap onto further lines inside its row rather than run past the right edge of the note, with $x_i$ math and a \CALL{Helper}{$x$} call in the middle of it and more words after that call too
NOTE
ROWS=$(( $(wc -l < "$TMP/n.md") - 2 ))
{
    echo "wait 1200"
    echo "resize 1100 1700"
    echo "wait 600"
    for i in $(seq 0 $((ROWS - 1))); do
        echo "bounds alg-num-$i"
        echo "bounds alg-content-$i"
    done
    echo "quit"
} > "$TMP/p.script"
OUT=$(TEPHRA_SCRIPT="$TMP/p.script" timeout 60 target/release/tephra "$TMP/n.md" | grep -E "BOUNDS")
echo "$OUT"
ROWS=$ROWS python3 - "$OUT" <<'PY'
import os, re, sys
out = sys.argv[1]
expected = int(os.environ["ROWS"])
nums, contents = {}, {}
for m in re.finditer(r"BOUNDS (alg-(?:num|content)-\d+) (none|([\d.]+) ([\d.]+) ([\d.]+) ([\d.]+))", out):
    key = m.group(1)
    if m.group(2) == "none":
        continue
    x, y, w, h = map(float, m.groups()[2:])
    (nums if key.startswith("alg-num") else contents)[int(key.rsplit("-", 1)[1])] = (x, y, w, h)
assert len(nums) == expected, f"expected {expected} number cells, got {len(nums)}"
xs = {round(v[0], 1) for v in nums.values()}
ws = {round(v[2], 1) for v in nums.values()}
hs = {round(v[3], 1) for v in nums.values()}
assert len(xs) == 1, f"number column x not aligned: {xs}"
assert len(ws) == 1, f"number column widths differ: {ws}"
assert len(hs) == 1, f"number cells have different heights (a number wrapped to two lines): {hs}"
chs = [v[3] for v in contents.values()]
assert max(hs) <= min(chs) + 2, f"number cell taller than its line: {hs} vs content {chs}"
cxs = {round(v[0], 1) for v in contents.values()}
num_x = next(iter(xs))
assert all(x > num_x for x in cxs), "content left of the number column"
assert len(cxs) >= 2, f"no per-depth indentation: {cxs}"
ys = [v[1] for k, v in sorted(nums.items())]
assert all(b > a for a, b in zip(ys, ys[1:])), "rows not in order"
rights = [v[0] + v[2] for v in contents.values()]
assert max(rights) <= 1100, f"a line runs past the window: {max(rights)}"
long_row = contents[max(contents)]
assert long_row[3] > 2 * min(chs), f"the long statement did not wrap: height {long_row[3]}"
assert nums[max(nums)][1] <= long_row[1] + 2, "the number of a wrapped line is not on its first line"
assert expected >= 20, "test note should have 20+ lines to exercise two-digit numbers"
print(f"ui-alglines: OK ({expected} rows, number cell {next(iter(ws))}x{next(iter(hs))}, {len(cxs)} indent levels)")
PY
