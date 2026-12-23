#!/usr/bin/env bash
# DOT graphs in the running app: a note with a graph in each of its two languages draws them without
# an error, and its PDF has their labels, dashes and caption.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
export TEPHRA_CONFIG_DIR="$TMP/cfg" TEPHRA_LOG="$TMP/log" TEPHRA_LOG_LEVEL=debug
mkdir -p "$TMP/vault" "$TMP/typ"
cat > "$TMP/vault/Graphs.md" <<'NOTE'
text

```dot
graph {
  node [xlabel="1/3"]
  s [style=filled, fillcolor=green4]
  s -- u -- w -- s
  w -- z [style=dashed, color=red]
  label="Shortest paths"
}
```

```graphviz
digraph { rankdir=LR; q_0 -> q_1 [label="read"]; q_1 -> q_1 }
```
NOTE
printf 'wait 800\nkey ctrl-p\ntype export current note\nkey enter\nwait 9000\nquit\n' > "$TMP/s.script"
fail() { echo "ui-dot: $1"; cat "$TMP/log"; exit 1; }
OUT=$(TEPHRA_TYPST_OUT="$TMP/typ" TEPHRA_PDF_OUT="$TMP/out.pdf" TEPHRA_SCRIPT="$TMP/s.script" timeout 40 target/release/tephra "$TMP/vault/Graphs.md" 2>/dev/null | grep '^PDF' || true)
grep -q 'loaded plugin dot-graphs' "$TMP/log" || fail "the plugin is not on"
grep -q 'plugin dot-graphs: ' "$TMP/log" && fail "the plugin could not draw"
grep -q 'warnings=\[\]' <<<"$OUT" || fail "no PDF, or one with warnings: $OUT"
TXT=$(pdftotext "$TMP/out.pdf" -)
for label in "Shortest paths" "1/3" "read" "q₀"; do
    grep -q "$label" <<<"$TXT" || fail "\"$label\" is not in the PDF"
done
grep -q 'dash: (' "$TMP/typ/main.typ" || fail "the dashed edge is missing"
echo "ui-dot: OK"
