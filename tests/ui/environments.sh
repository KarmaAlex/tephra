#!/usr/bin/env bash
# Environments of Academic Notes: one is added in the settings and numbers a note's callouts, a
# built-in one is renamed, the added one is deleted and brought back. Synthetic vault.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
fail() { echo "ui-environments: $1"; exit 1; }
mkdir "$TMP/vault" "$TMP/config"
cat > "$TMP/vault/n.md" <<'NOTE'
# Title

## First
> [!theorem] Bound
> body

> [!open-problem] Rate
> body
^rate

See [[#^rate]].
NOTE
SETTINGS="$TMP/vault/.tephra/plugins/academic-notes.json"
PAGE='key ctrl-,
wait 500
clickk settings-page:plugins
wait 400
scroll 1120 800 500
wait 300
clickk gear:academic-notes
wait 600
scroll 420 800 500
wait 400'
run() { TEPHRA_CONFIG_DIR="$TMP/config" TEPHRA_SCRIPT="$1" timeout 40 target/release/tephra "$TMP/vault/n.md"; }

# add one by its name alone, then rename the theorem; Enter leaves the window open
cat > "$TMP/add.script" <<S
wait 900
resize 1280 860
wait 300
numbers
$PAGE
clickk env:add
wait 500
shown env:create settings:type:field
clickk settings:name:field
wait 200
type Open problem
wait 300
clickk env:create
wait 700
shown env:preview env:used env:last
clickk settings:short-name:field
wait 200
type op
key enter
wait 400
shown env:preview
key escape
wait 500
$PAGE
clickk env:thm
wait 500
clickk settings:name:field
wait 200
type Satz
wait 500
key escape
wait 500
numbers
quit
S
OUT=$(run "$TMP/add.script" | grep -E "NUMBERS|SHOWN|not on screen" || true)
echo "$OUT"
[ "$OUT" = 'NUMBERS ["Theorem 1.1"]
SHOWN env:create settings:type:field
SHOWN env:preview env:used env:last
SHOWN env:preview
NUMBERS ["Satz 1.1", "Open problem 1.1"]' ] || fail "adding or renaming"
python3 - "$SETTINGS" <<'P' || fail "the settings on disk differ"
import json, sys
s = json.load(open(sys.argv[1]))
added = json.loads(s["customEnvironments"])
assert added == {"open-problem": {"name": "Open problem", "abbr": "op", "style": "thm", "numbered": True}}, added
changed = json.loads(s["referenceOverrides"])
assert changed == {"thm": {"name": "Satz"}}, changed
P

# delete it, then undo that
cat > "$TMP/delete.script" <<S
wait 900
resize 1280 860
wait 300
$PAGE
clickk env:open-problem
wait 500
scroll 900 800 500
wait 400
clickk env:last
wait 600
numbers
scroll 420 800 500
wait 400
clickk env:undo
wait 600
numbers
quit
S
OUT=$(run "$TMP/delete.script" | grep -E "NUMBERS|not on screen" || true)
echo "$OUT"
[ "$OUT" = 'NUMBERS ["Satz 1.1"]
NUMBERS ["Satz 1.1", "Open problem 1.1"]' ] || fail "deleting or undoing"
echo "ui-environments: OK"
