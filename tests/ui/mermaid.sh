#!/usr/bin/env bash
# Mermaid diagrams in the running app: a note with one drawn from plain shapes, one drawn from SVG
# and one with a mistake shows them without a failure, and its PDF has the labels of the first two
# and all of one that is taller than a page.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
export TEPHRA_CONFIG_DIR="$TMP/cfg" TEPHRA_LOG="$TMP/log" TEPHRA_LOG_LEVEL=debug
mkdir -p "$TMP/vault"
cat > "$TMP/vault/Diagrams.md" <<'NOTE'
text

```mermaid
flowchart LR
  A[Draft] --> B{Ready?}
  B -->|yes| C[Publish]
  B -->|no| A
```

```mermaid
sequenceDiagram
  actor A as Alice Smith
  A->>Bob: Hello there
```

```mermaid
flowchart LR
  A[Never closed
```

```mermaid
sequenceDiagram
NOTE
for i in $(seq 60); do echo "  A->>B: Message $i"; done >> "$TMP/vault/Diagrams.md"
echo '```' >> "$TMP/vault/Diagrams.md"
printf 'wait 2500\nkey ctrl-p\ntype export current note\nkey enter\nwait 9000\nquit\n' > "$TMP/s.script"
fail() { echo "ui-mermaid: $1"; cat "$TMP/log"; exit 1; }
OUT=$(TEPHRA_PDF_OUT="$TMP/out.pdf" TEPHRA_SCRIPT="$TMP/s.script" timeout 40 target/release/tephra "$TMP/vault/Diagrams.md" 2>/dev/null | grep '^PDF' || true)
grep -q 'loaded plugin mermaid' "$TMP/log" || fail "the plugin is not on"
grep -q 'plugin mermaid: ' "$TMP/log" && fail "the plugin could not draw"
grep -q 'warnings=\[\]' <<<"$OUT" || fail "no PDF, or one with warnings: $OUT"
TXT=$(pdftotext "$TMP/out.pdf" -)
for label in "Ready?" "Publish" "Alice Smith" "Hello there" "Never closed" "Message 60"; do
    grep -q "$label" <<<"$TXT" || fail "\"$label\" is not in the PDF"
done
echo "ui-mermaid: OK"
