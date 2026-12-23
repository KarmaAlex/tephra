#!/usr/bin/env bash
# External plugins: the ones that come with the app are on, one from the per-user folder is off
# until it is turned on in Settings, a broken one or one inside a vault is left out, and a module
# that is not valid shows an error in its block while the app carries on.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
export TEPHRA_CONFIG_DIR="$TMP/cfg" TEPHRA_LOG="$TMP/log" TEPHRA_LOG_LEVEL=debug
V="$TMP/vault"
mkdir -p "$V/.tephra/plugins/sneaky" "$TMP/cfg/plugins/mine" "$TMP/cfg/plugins/broken"
CHARTS=target/release/plugins/charts
sed 's/"charts"/"mine"/; s/"Charts"/"Mine"/; s/"chart"/"mine"/' $CHARTS/plugin.json > "$TMP/cfg/plugins/mine/plugin.json"
sed 's/"charts"/"sneaky"/' $CHARTS/plugin.json > "$V/.tephra/plugins/sneaky/plugin.json"
echo '{' > "$TMP/cfg/plugins/broken/plugin.json"
# not a module: turning the plugin on must only affect its block
echo nonsense > "$TMP/cfg/plugins/mine/plugin.wasm"
printf 'text\n\n```chart\ntype: bar\nseries:\n  - data: [1, 2]\n```\n\n```mine\ntype: bar\n```\n' > "$V/A.md"
cat > "$TMP/s.script" <<'SCRIPT'
wait 1200
mark TMP/before
key ctrl-,
wait 800
clickk settings-page:plugins
wait 600
scroll 3000 800 500
wait 400
clickk settings:mine:control
wait 800
key escape
wait 600
state
quit
SCRIPT
sed -i "s|TMP|$TMP|" "$TMP/s.script"
OUT=$(TEPHRA_SCRIPT="$TMP/s.script" timeout 40 target/release/tephra "$V/A.md" 2>/dev/null | grep '^STATE')
fail() { echo "ui-plugins: $1"; cat "$TMP/log"; exit 1; }
grep -q 'loaded plugin charts' "$TMP/log" || fail "the shipped plugin is not on"
grep -q 'plugin charts: ' "$TMP/log" && fail "the shipped plugin could not draw"
grep -q 'loaded plugin mine' "$TMP/log" && fail "an installed plugin started on"
grep -q 'plugin mine turned on' "$TMP/log" || fail "the installed plugin is not in Settings"
grep -q 'broken left out' "$TMP/log" || fail "the broken plugin is not reported"
grep -q 'sneaky' "$TMP/log" && fail "a plugin inside the vault was looked at"
grep -q 'plugin mine: plugin.wasm is not valid' "$TMP/log" || fail "the invalid module is not reported"
[[ -n $OUT ]] || fail "the app did not carry on"
grep -q '"mine"' "$V/.tephra/plugins.json" || fail "the choice was not saved"
echo "ui-plugins: OK"
