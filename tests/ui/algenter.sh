#!/usr/bin/env bash
# Enter at the end of a `\FOR{…}` line in an [!algorithm] callout: a blank `> ` line is opened
# for the body and `> \ENDFOR` appears below it; in a [!note] callout the same `\IF{…}` line just
# continues the quote, with no closing statement. Synthetic note in a temporary vault.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
printf '# T\n> [!note] N\n> \\IF{x}\n> plain\n> [!algorithm] A\n> \\FOR{each $v$}\n> \\STATE visit $v$' > "$TMP/n.md"
OUT=$(TEPHRA_SCRIPT=tests/ui/algenter.script timeout 60 target/release/tephra "$TMP/n.md" | grep -E "STATE")
echo "$OUT"
expect_re() { grep -qE -- "$1" <<<"$OUT" || { echo "ui-algenter: FAILED, expected /$1/"; exit 1; }; }
expect_re 'line=6 .* text="> \\FOR'
expect_re 'line=7 .* text="> [|]"'        # the blank quoted line, caret between the statements
expect_re 'line=8 .* text="> \\E'
expect_re 'line=3 .* text="> \\IF'
expect_re 'line=4 .* text="> [|]"'         # not an algorithm callout: plain quote continuation…
expect_re 'line=5 .* text="> pl'
echo "ui-algenter: OK"
