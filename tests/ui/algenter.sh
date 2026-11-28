#!/usr/bin/env bash
# Enter at the end of a `\FOR{…}` line in an [!algorithm] callout: a blank `> ` line is opened
# for the body and `> \ENDFOR` appears below it; in a [!note] callout the same `\IF{…}` line just
# continues the quote, with no closing statement. Enter on a `\IF{…}` that already has its
# `\ENDIF` adds a plain quoted line and no second closer. Synthetic notes in a temporary vault.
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
# an opener that is already closed: one new quoted line, still one \ENDIF
printf '> [!algorithm] A\n> \\IF{x}\n> \\STATE y\n> \\ENDIF' > "$TMP/c.md"
printf 'wait 800\nkey ctrl-end\nkey up\nkey up\nkey end\nstate\nkey enter\nwait 200\nstate\nwait 1600\nquit\n' > "$TMP/c.script"
OUT=$(TEPHRA_SCRIPT="$TMP/c.script" timeout 60 target/release/tephra "$TMP/c.md" | grep -E "STATE")
echo "$OUT"
expect_re 'line=3 .* text="> [|]"'          # STATE lines are 1-based
[ "$(grep -c '' "$TMP/c.md")" = 5 ] || { echo "ui-algenter: FAILED, the edit was not saved"; cat "$TMP/c.md"; exit 1; }
[ "$(grep -c 'ENDIF' "$TMP/c.md")" = 1 ] || { echo "ui-algenter: FAILED, a closed \\IF got a second \\ENDIF"; cat "$TMP/c.md"; exit 1; }
echo "ui-algenter: OK"
