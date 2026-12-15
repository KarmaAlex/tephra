#!/usr/bin/env bash
# Logging: every session writes logs/latest.log in the per-user folder, the previous one is renamed
# after the time it began, and only the configured number of past logs is kept. The level and the
# number are changed in Settings → Logging. No log ever contains note text.
# SHOT=<dir> saves a screenshot.
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$(mktemp -d)
trap 'rm -rf "$ROOT"' EXIT
V="$ROOT/vault"; LOGS="$ROOT/cfg/logs"
mkdir -p "$V/.obsidian" "$ROOT/cfg"
printf 'zanzibar text\n' > "$V/a.md"
export TEPHRA_CONFIG_DIR="$ROOT/cfg"
unset TEPHRA_LOG TEPHRA_LOG_LEVEL
fail() { echo "ui-logging: $1"; [ ! -f "$LOGS/latest.log" ] || cat "$LOGS/latest.log"; exit 1; }
run() { TEPHRA_SCRIPT="$ROOT/s.script" timeout 40 target/release/tephra "$V/a.md" 2>/dev/null | grep -E '^BOUNDS' || true; }
has() { grep -qE "$1" "$LOGS/latest.log" || fail "latest.log has no line matching: $1"; }
lacks() { ! grep -qE "$1" "$LOGS/latest.log" || fail "latest.log has a line matching: $1"; }

# 1. the default level: the session and its notes, but no saves; then the settings are changed
cat > "$ROOT/s.script" <<SCRIPT
wait 1200
type xylophone
key ctrl-s
wait 400
key ctrl-,
wait 1500
click 300 159
wait 300
type logging
wait 1200
bounds settings:logging-level:field
bounds settings:past-logs-to-keep:field
${SHOT:+shot $SHOT/logging.png}
clickk settings:past-logs-to-keep:field
key ctrl-a
type 99
wait 300
key ctrl-a
type 2
wait 300
clickk settings:logging-level:field
wait 400
key down 4
key enter
wait 500
key escape
wait 500
key ctrl-w
wait 500
quit
SCRIPT
OUT=$(run); echo "$OUT"
grep -q 'field none' <<<"$OUT" && fail "the Logging page was not drawn"
has 'INFO  tephra: Tephra [0-9]+\.[0-9]+'
has 'INFO  tephra: system: '
has "INFO .*opening vault: $V"
has 'INFO .*opened a\.md'
has 'INFO .*closed a\.md'
has 'INFO .*closing vault: '
has 'INFO .*log level set to debug'
BEFORE=$(sed '/log level set to/q' "$LOGS/latest.log")
! grep -q ' DEBUG ' <<<"$BEFORE" || fail "debug lines at the default level"
has ' DEBUG '
grep -q '"logsKept": 2' "$ROOT/cfg/settings.json" && grep -q '"logLevel": "debug"' "$ROOT/cfg/settings.json" || fail "not saved: $(cat "$ROOT/cfg/settings.json")"

# 2. later sessions use the saved level and keep two past logs
cat > "$ROOT/s.script" <<SCRIPT
wait 1000
type xylophone
key ctrl-s
wait 400
quit
SCRIPT
for _ in 1 2 3; do run; done
has 'DEBUG .*saved .*a\.md'
[ "$(ls "$LOGS" | grep -cE '^[0-9]{4}-[0-9]{2}-[0-9]{2}_[0-9]{2}-[0-9]{2}-[0-9]{2}(-[0-9]+)?\.log$')" -eq 2 ] || fail "past logs: $(ls "$LOGS")"
[ "$(ls "$LOGS" | wc -l)" -eq 3 ] || fail "files: $(ls "$LOGS")"

# 3. the environment overrides the level
TEPHRA_LOG_LEVEL=error run
lacks ' DEBUG |opened a\.md'

! grep -rqE 'zanzibar|xylophone' "$LOGS" || fail "a log contains note text"
echo "ui-logging: OK"
