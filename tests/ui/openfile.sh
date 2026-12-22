#!/usr/bin/env bash
# Opening a single file (`tephra <note.md>`), the way Obsidian does: a note inside a vault opens
# that vault, even when another one was opened last; a file in no vault opens on top of the last
# vault with its saved workspace, editable outside it (and never entering the vault's index or
# workspace.json, but reloading when another program changes it); with no vault remembered, the
# folder holding the file opens instead. Needs a display.
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$(mktemp -d)
trap 'rm -rf "$ROOT"' EXIT
V="$ROOT/vault"
OUT="$ROOT/out"
mkdir -p "$V/.obsidian" "$V/.tephra" "$ROOT/cfg" "$OUT"
printf '# A\n' > "$V/A.md"
printf '# Outside\n' > "$OUT/O.md"
# the vault's saved workspace: A.md open
printf '{"main":{"type":"tabs","active":0,"children":[{"type":"leaf","state":{"type":"markdown","file":"A.md","mode":"live"}}]},"active":0}' > "$V/.tephra/workspace.json"
printf '{"last":"%s","recent":["%s"]}' "$V" "$V" > "$ROOT/cfg/vaults.json"
fail() { echo "ui-openfile: $1"; exit 1; }

# 1. a file outside the last vault: the vault opens (A.md restored), the file on top, editable
cat > "$ROOT/s.script" <<SCRIPT
wait 800
ws-root
ws-tabs
type  hello
wait 1600
state
quit
SCRIPT
export TEPHRA_CONFIG_DIR="$ROOT/cfg"
RUN=$(TEPHRA_SCRIPT="$ROOT/s.script" timeout 40 target/release/tephra "$OUT/O.md" | grep -E "^(ROOT|TABS|STATE)")
echo "$RUN"
grep -qxF "ROOT $V" <<<"$RUN" || fail "the last vault did not open: $RUN"
grep -qF "TABS active=1 [\"A.md\", \"$OUT/O.md\"]" <<<"$RUN" || fail "workspace restored + outside file on top: $RUN"
grep -qF 'dirty=false' <<<"$RUN" || fail "the outside file was not autosaved: $RUN"
grep -qF 'hello' "$OUT/O.md" || fail "the edit did not reach the file on disk"
grep -qF '"file": "A.md"' "$V/.tephra/workspace.json" || fail "the saved workspace lost A.md"
! grep -qF 'O.md' "$V/.tephra/workspace.json" || fail "the outside file leaked into the vault's workspace.json"

# 3. a note inside another vault opens that vault, not the last one
W="$ROOT/other"
mkdir -p "$W/.obsidian" "$W/Sub"
printf '# B\n' > "$W/Sub/B.md"
cat > "$ROOT/s3.script" <<SCRIPT
wait 800
ws-root
ws-tabs
quit
SCRIPT
RUN3=$(TEPHRA_SCRIPT="$ROOT/s3.script" timeout 40 target/release/tephra "$W/Sub/B.md" | grep -E "^(ROOT|TABS)")
echo "$RUN3"
grep -qxF "ROOT $W" <<<"$RUN3" || fail "a note in another vault did not open its vault: $RUN3"
grep -qF '"Sub/B.md"' <<<"$RUN3" || fail "the note did not open as a vault note: $RUN3"

# 4. another program changes the outside file while its tab is open: the tab reloads it
printf '# Before\n' > "$OUT/E.md"
printf 'mark %s\nwaittext Changed elsewhere\nstate\nquit\n' "$ROOT/ready" > "$ROOT/s4.script"
( timeout 30 sh -c 'until [ -e "$0" ]; do sleep 0.05; done' "$ROOT/ready"; printf '# Changed elsewhere\n' > "$OUT/E.md.tmp"; mv "$OUT/E.md.tmp" "$OUT/E.md" ) &
RUN4=$(TEPHRA_SCRIPT="$ROOT/s4.script" timeout 40 target/release/tephra "$OUT/E.md" | grep -E "^STATE") || fail "the outside file's tab did not pick up the external change"
wait
echo "$RUN4"
grep -qF 'Changed elsewhere' <<<"$RUN4" || fail "the outside file's tab did not pick up the external change: $RUN4"

# 2. no vault remembered: the folder holding the file opens, the file editable in it
printf '# Solo\n' > "$OUT/S.md"
cat > "$ROOT/s2.script" <<SCRIPT
wait 800
ws-root
ws-tabs
type  solo
wait 1600
quit
SCRIPT
unset TEPHRA_CONFIG_DIR
RUN2=$(TEPHRA_SCRIPT="$ROOT/s2.script" timeout 40 target/release/tephra "$OUT/S.md" | grep -E "^(ROOT|TABS)")
echo "$RUN2"
grep -qxF "ROOT $OUT" <<<"$RUN2" || fail "without a remembered vault the file's folder did not open: $RUN2"
grep -qF '"S.md"' <<<"$RUN2" || fail "the file did not open: $RUN2"
grep -qF 'solo' "$OUT/S.md" || fail "the edit did not reach the file on disk"
echo "ui-openfile: OK"
