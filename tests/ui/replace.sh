#!/usr/bin/env bash
# Replace, on temporary vaults. In a note: Ctrl+H, Enter replaces the selected match, Ctrl+Enter
# all of them, one undo takes that back, and Reading view changes nothing. In all notes:
# Ctrl+Shift+H, in one note or all of them, open or not, with groups, and Undo, which leaves a
# note alone that changed since.
set -euo pipefail
cd "$(dirname "$0")/../.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
export TEPHRA_CONFIG_DIR="$TMP/config" TEPHRA_DATA_DIR="$TMP/data"
fail() { echo "ui-replace: $1"; exit 1; }
is() { cmp -s "$1" <(printf "$2") || { echo "$1 is:"; cat "$1"; fail "$3"; }; }
run() { TEPHRA_SCRIPT="$1" timeout 60 target/release/tephra "$2"; }

V="$TMP/note"
mkdir -p "$V/.obsidian"
printf 'one cat\n\ntwo cat\n\nthree cat\n' > "$V/A.md"
cat > "$TMP/note.script" <<SCRIPT
wait 900
key ctrl-h
type cat
wait 100
clickk find-replacement
type dog
key enter
wait 100
key ctrl-s
mark $V/one
wait 1500
key ctrl-enter
wait 300
key escape
key ctrl-z
wait 1500
quit
SCRIPT
run "$TMP/note.script" "$V/A.md" > /dev/null &
APP=$!
for _ in $(seq 100); do [ -e "$V/one" ] && break; sleep 0.1; done
sleep 0.5
is "$V/A.md" 'one dog\n\ntwo cat\n\nthree cat\n' "Enter replaces the selected match only"
wait $APP
is "$V/A.md" 'one dog\n\ntwo cat\n\nthree cat\n' "one undo takes back replacing all"

printf '2026-12-24 and 2025-01-02\n' > "$V/B.md"
cat > "$TMP/regex.script" <<'SCRIPT'
wait 900
key ctrl-h
key alt-r
type (\d+)-(\d+)-(\d+)
clickk find-replacement
type $3/$2/$1
wait 100
clickk find-replace-all
wait 300
key ctrl-e
wait 300
key ctrl-h
wait 100
key ctrl-a
type changed
key ctrl-enter
wait 1500
quit
SCRIPT
run "$TMP/regex.script" "$V/B.md" > /dev/null
is "$V/B.md" '24/12/2026 and 02/01/2025\n' "groups, and no change in Reading view"

V="$TMP/vault"
mkdir -p "$V/.obsidian" "$V/Sub"
printf 'k=v and x=y\n' > "$V/Open.md"
printf '\xef\xbb\xbfa=b\r\n' > "$V/Sub/Closed.md"
printf 'c=d\n' > "$V/Other.md"
printf 'nothing\n' > "$V/None.md"
cat > "$TMP/vault.script" <<SCRIPT
wait 900
key ctrl-shift-h
wait 300
key alt-r
type (\\w)=(\\w)
clickk search-replacement
type \$2=\$1
wait 200
clickk search-replace:Other.md
wait 500
mark $TMP/single
wait 1500
key ctrl-enter
wait 500
mark $TMP/all
wait 2500
clickk search-undo
wait 1000
quit
SCRIPT
run "$TMP/vault.script" "$V/Open.md" > "$TMP/out" &
APP=$!
for _ in $(seq 100); do [ -e "$TMP/single" ] && break; sleep 0.1; done
is "$V/Other.md" 'd=c\n' "replacing in one note"
is "$V/Sub/Closed.md" '\xef\xbb\xbfa=b\r\n' "the other notes stay"
for _ in $(seq 100); do [ -e "$TMP/all" ] && break; sleep 0.1; done
is "$V/Open.md" 'v=k and y=x\n' "replacing in an open note"
is "$V/Sub/Closed.md" '\xef\xbb\xbfb=a\r\n' "replacing in a closed note, after its byte order mark"
is "$V/Other.md" 'c=d\n' "replacing all includes the note replaced before"
printf 'edited elsewhere\n' > "$V/Other.md"
wait $APP
grep REPLACE "$TMP/out"
is "$V/Open.md" 'k=v and x=y\n' "undo in an open note"
is "$V/Sub/Closed.md" '\xef\xbb\xbfa=b\r\n' "undo in a closed note"
is "$V/Other.md" 'edited elsewhere\n' "undo leaves a note that changed since"
is "$V/None.md" 'nothing\n' "a note without a match"
grep -qF 'REPLACE Replaced 4 matches in 3 notes.' "$TMP/out" || fail "what was replaced"
grep -qF 'REPLACE Restored 2 notes. Not restored' "$TMP/out" || fail "what was restored"
echo "ui-replace: OK"
