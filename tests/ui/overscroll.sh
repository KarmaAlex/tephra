#!/usr/bin/env bash
# Regression: scrolling far past the top of a note within one frame left it partly or entirely
# blank, because the blocks to draw were chosen from the scroll offset before it was limited to
# the content. Text on screen at the top must be drawn in the same place after such a scroll.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
fail() { echo "ui-overscroll: $1"; exit 1; }
mkdir -p "$TMP/vault" "$TMP/config"
# every paragraph is 15 bytes long, blank line included
for i in $(seq 100 160); do printf 'Paragraph %s\n\n' "$i"; done > "$TMP/vault/n.md"
POSITIONS=$(for i in $(seq 0 12); do echo "pos $((i * 15))"; done)
# 1000 px left the lower part blank, 3000 px everything
for PX in 1000 3000; do
  printf '%s\n' "resize 1000 800" "wait 900" "$POSITIONS" "scroll -$PX" "wait 300" "$POSITIONS" quit > "$TMP/s.script"
  TEPHRA_CONFIG_DIR="$TMP/config" TEPHRA_SCRIPT="$TMP/s.script" timeout 40 target/release/tephra "$TMP/vault/n.md" | grep '^POS' > "$TMP/out" || true
  BEFORE=$(head -13 "$TMP/out") AFTER=$(tail -n +14 "$TMP/out")
  [ "$(wc -l <<<"$BEFORE")" = 13 ] || fail "paragraphs missing before scrolling: $BEFORE"
  [ "$BEFORE" = "$AFTER" ] || fail "$PX px past the top, drawn before: $(wc -l <<<"$BEFORE") paragraphs, after: $(grep -c POS <<<"$AFTER" || true)"
done
echo "ui-overscroll: OK"
