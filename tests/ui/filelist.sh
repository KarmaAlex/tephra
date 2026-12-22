#!/usr/bin/env bash
# The file list uses all its height: the empty space after the last file scrolls with it. There a
# right-click creates a note at the vault's root; Shift+F10 opens the selected file's menu.
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$(mktemp -d)
trap 'rm -rf "$ROOT"' EXIT
V="$ROOT/vault"; mkdir -p "$V/.obsidian" "$V/Sub"
for i in $(seq -w 1 60); do printf 'x\n' > "$V/N$i.md"; done
fail() { echo "ui-filelist: $1"; exit 1; }
cat > "$ROOT/t.script" <<SCRIPT
wait 800
resize 1100 700
wait 400
bounds tree:end
shown tree:N10.md tree:N60.md
scroll 5000 100 400
wait 400
shown tree:N10.md tree:N60.md
bounds tree:N60.md
rclickk tree:end
wait 400
key down
key enter
wait 400
type Zed
key enter
wait 500
ws-tabs
quit
SCRIPT
OUT=$(TEPHRA_SCRIPT="$ROOT/t.script" timeout 40 target/release/tephra "$V" | grep -E "^(TABS|BOUNDS|SHOWN|RCLICKK)" || true)
echo "$OUT"
[ -f "$V/Zed.md" ] || fail "no note at the vault's root"
read -r _ _ _ END _ H <<<"$(grep 'tree:end' <<<"$OUT")"
read -r _ _ _ LAST _ LH <<<"$(grep 'BOUNDS tree:N60' <<<"$OUT")"
[ "$((LAST + LH))" -le "$((END + 1))" ] || fail "no space after the last file"
[ "$(grep SHOWN <<<"$OUT" | paste -sd'|')" = "SHOWN tree:N10.md|SHOWN tree:N60.md" ] || fail "scrolling"
echo "ui-filelist: OK"
