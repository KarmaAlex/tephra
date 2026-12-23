#!/usr/bin/env bash
# Types LaTeX snippets in the running app (keystrokes through the real input path) on a
# temporary vault, using the built-in default snippet set.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
printf 'a ' > "$TMP/note.md"
OUT=$(TEPHRA_SCRIPT=tests/ui/snippets.script timeout 60 target/release/tephra "$TMP/note.md" | grep STATE)
echo "$OUT"
expect() { grep -qF -- "$1" <<<"$OUT" || { echo "ui-snippets: FAILED, expected $1"; exit 1; }; }
expect 'text="a ${}|{}$"'
expect 'text="a ${}x^{2}|{}$"'
expect 'text="a ${}x^{2}{}$|"'
expect 'text="|"'
expect 'text="\frac{\alpha}{|}"'

# a snippet function that throws: the key is typed, the message goes to the terminal, and the log
# names the snippet without quoting it
V="$TMP/own"; CFG="$TMP/cfg"
mkdir -p "$V/.tephra/plugins" "$CFG"
printf 'a ' > "$V/note.md"
echo '{"snippetsFileLocation": "s.js"}' > "$V/.tephra/plugins/latex-suite.json"
echo 'export default [{trigger: "qz", replacement: () => { throw new Error("zanzibar"); }, options: "tA"}]' > "$V/s.js"
printf 'wait 1200\nkey ctrl-end\ntype qz\nstate\nquit\n' > "$TMP/own.script"
OUT=$(TEPHRA_CONFIG_DIR="$CFG" TEPHRA_SCRIPT="$TMP/own.script" timeout 60 target/release/tephra "$V/note.md" 2>&1)
expect 'text="a qz|"'
expect 'zanzibar'
grep -q 'WARN .*latex-suite: definition 0 failed' "$CFG/logs/latest.log" || { echo "ui-snippets: FAILED, the log does not name the snippet"; exit 1; }
! grep -q 'zanzibar' "$CFG/logs/latest.log" || { echo "ui-snippets: FAILED, the log quotes the snippet"; exit 1; }
echo "ui-snippets: OK"
