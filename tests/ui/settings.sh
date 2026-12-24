#!/usr/bin/env bash
# Settings layout: every page puts its settings in the same two columns — the title and its
# description on the left, the control in one fixed-width column on the right — so every control
# starts and ends at the same x, and none of them can be pushed past the page's edge or overlap its
# description. Each kind of control also writes what it is given: the switch, the choice of a few,
# the dropdown, the text box and the number box's stepper. A theme is chosen by clicking its
# preview, a plugin's settings open from its gear, the search finds settings on every page, and in
# a narrow window the list of pages and a page take turns.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
printf 'nothing yet\n' > "$TMP/a.md"
cat > "$TMP/s.script" <<'SCRIPT'
wait 800
resize 1280 860
wait 400
key ctrl-,
wait 2000
# Editor: switches, each in the field column, the description to their left
bounds settings:auto-pair-brackets:field
bounds settings:auto-pair-brackets:control
bounds settings:centre-maths-blocks:field
bounds settings:centre-maths-blocks:control
clickk settings:auto-pair-brackets:control
wait 600
# Appearance: a choice of a few and a dropdown
clickk settings-page:appearance
wait 600
bounds settings:colours:field
bounds settings:interface-scale:field
clickk settings:colours:light
wait 600
bounds theme:default
bounds theme:catppuccin-macchiato
clickk theme:tidepool
wait 600
theme
# Shortcuts: the keys right-aligned in the very same column
clickk settings-page:shortcuts
wait 600
bounds hotkeys:app:save:field
bounds hotkeys:app:open-settings:field
# Templates: text boxes
clickk settings-page:plugins
wait 600
scroll 420
wait 300
clickk gear:templates
wait 600
bounds settings:template-folder:field
bounds settings:date-format:field
clickk settings:template-folder:field
wait 300
type tmpl
wait 400
# Graph view: a number box, stepped up with its +
clickk settings-page:plugins
wait 600
scroll 200
wait 300
clickk gear:graph
wait 600
bounds settings:centre-force:field
clickk settings:centre-force:field 84 0
wait 500
# the search looks at every page
clickk settings-search
wait 200
type folder
wait 600
shown settings:template-folder:field settings:attachment-folder:field settings:save-new-attachments-in:field settings:auto-pair-brackets:field
clickk settings-page:about
wait 600
bounds about:app
bounds about:attributions
# narrow: a page, then the list of pages
resize 560 800
wait 600
shown settings-back settings-page:editor about:app
clickk settings-back
wait 400
shown settings-back settings-page:editor about:app
quit
SCRIPT
run() { TEPHRA_SCRIPT="$TMP/s.script" timeout 30 target/release/tephra "$TMP" | grep -E "^(BOUNDS|THEME |SHOWN |CLICKK)"; }
OUT=$(run); echo "$OUT"
fail() { echo "ui-settings: $1"; exit 1; }

# every row measured (each page was really open: a row that isn't on screen reads `none`)
grep -q ':field none' <<<"$OUT" && fail "a row was not on screen: $(grep ':field none' <<<"$OUT" | tr '\n' ' ')"
ROWS=$(grep -cE 'BOUNDS .*:field ' <<<"$OUT") || true
[ "$ROWS" -ge 9 ] || fail "only $ROWS rows were drawn"

# one column for every page: the same x and the same width everywhere
X=$(awk '/^BOUNDS .*:field /{print $3}' <<<"$OUT" | sort -u)
W=$(awk '/^BOUNDS .*:field /{print $5}' <<<"$OUT" | sort -u)
[ "$(wc -l <<<"$X")" -eq 1 ] || fail "the field columns start at different x: $(tr '\n' ' ' <<<"$X")"
[ "$(wc -l <<<"$W")" -eq 1 ] || fail "the field columns differ in width: $(tr '\n' ' ' <<<"$W")"
RIGHT=$((X + W))

# a control ends where its column ends, so nothing overlaps the description or leaves the page
while read -r key control_x _ control_w _; do
    [ "$((control_x + control_w))" -eq "$RIGHT" ] || fail "$key ends at $((control_x + control_w)), the column at $RIGHT"
done < <(grep -E 'BOUNDS .*:control ' <<<"$OUT" | sed 's/^BOUNDS //')

# and each kind of control saves what it was given
grep -q '"autoPairBrackets": false' "$TMP/.tephra/app.json" || fail "the switch did not save"
grep -q '"baseTheme": "light"' "$TMP/.tephra/app.json" || fail "the choice did not save"
grep -q '"cssTheme": "Tidepool"' "$TMP/.tephra/app.json" || fail "the theme preview did not save"
grep -qF 'THEME dark=false bg=#f4faf9' <<<"$OUT" || fail "the chosen theme did not apply"
grep -q '"folder": "tmpl"' "$TMP/.tephra/plugins/templates.json" || fail "the text box did not save"
grep -q '"centerStrength": 1.52' "$TMP/.tephra/plugins/graph.json" || fail "the number box's + did not save"

# the search finds settings of two pages and hides the rest; a narrow window shows one screen at a time
[ "$(grep '^SHOWN' <<<"$OUT")" = $'SHOWN settings:template-folder:field settings:attachment-folder:field\nSHOWN settings-back about:app\nSHOWN settings-page:editor' ] || fail "search or the narrow window"

# the About page is drawn, and the command line reports a version
[ "$(grep -cE 'BOUNDS about:(app|attributions) [0-9]+ ' <<<"$OUT")" -eq 2 ] || fail "the About page was not drawn"
grep -qE '^tephra [0-9]+\.[0-9]+\.[0-9]+$' <<<"$(target/release/tephra --version)" || fail "--version printed no version"
echo "ui-settings: OK"
