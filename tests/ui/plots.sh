#!/usr/bin/env bash
# Plots and Obsidian's graph cache in the running app: with the cache on, saving a note writes
# each graph's SVG under the name obsidian-desmos looks for; editing the graph and saving again
# replaces that file (the old one goes to the trash) instead of adding another.
# Synthetic note in a temporary vault.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/.tephra/plugins" "$TMP/.obsidian/plugins/obsidian-desmos"
echo '{"cache": {"enabled": true, "location": "Filesystem", "directory": "graphs"}}' > "$TMP/.obsidian/plugins/obsidian-desmos/data.json"
printf 'text\n\n```desmos-graph\ny=x\n```\n' > "$TMP/n.md"
cp -r "$TMP/.obsidian" "$TMP/obsidian-before"
run() { printf "$1" > "$TMP/s.script"; TEPHRA_SCRIPT="$TMP/s.script" timeout 30 target/release/tephra "$TMP/n.md"; }
svgs() { ls "$TMP/graphs" 2>/dev/null | grep -c '^desmos-graph-[0-9a-f]\{64\}\.svg$' || true; }
# an edit outside the graph: the graph's file is written
run 'wait 900\nkey end\ntype !\nkey ctrl-s\nwait 600\nquit\n' >/dev/null
[ "$(svgs)" = 1 ] || { echo "ui-plots: expected 1 cached graph, found $(svgs)"; exit 1; }
FIRST=$(ls "$TMP/graphs")
# the graph edited: still one file, with another name
run 'wait 900\nfind y=x\nkey end\ntype +1\nkey ctrl-s\nwait 800\nquit\n' >/dev/null
grep -q 'y=x+1' "$TMP/n.md" || { echo "ui-plots: edit did not land"; cat "$TMP/n.md"; exit 1; }
[ "$(svgs)" = 1 ] || { echo "ui-plots: expected the edited graph to replace its file, found $(svgs)"; ls "$TMP/graphs"; exit 1; }
[ "$(ls "$TMP/graphs")" != "$FIRST" ] || { echo "ui-plots: file not renamed after the edit"; exit 1; }
grep -q '<svg' "$TMP/graphs/"*.svg || { echo "ui-plots: not an SVG"; exit 1; }
diff -r "$TMP/.obsidian" "$TMP/obsidian-before" >/dev/null || { echo "ui-plots: .obsidian was modified"; exit 1; }
# cache off: nothing written
rm -rf "$TMP/graphs"
echo '{"obsidianCache": "off"}' > "$TMP/.tephra/plugins/plots.json"
run 'wait 900\nkey end\ntype !\nkey ctrl-s\nwait 600\nquit\n' >/dev/null
[ ! -d "$TMP/graphs" ] || { echo "ui-plots: wrote the cache while it is off"; exit 1; }
echo "ui-plots: OK"
