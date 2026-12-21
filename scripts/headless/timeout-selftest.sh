#!/usr/bin/env bash
# Checks HEADLESS_TIMEOUT reaps the whole session: scripts/headless/timeout-selftest.sh
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
inner=$(mktemp)
echo 'sleep 300 & sleep 300' >"$inner"
HEADLESS_TIMEOUT=3 WS_OUT=/tmp/ws-headless/tselftest "$HERE/run.sh" tselftest "$inner"
rc=$?
sleep 1
left=$(pgrep -af "ws-tselftest|$inner" | grep -v pgrep | grep -v timeout-selftest)
rm -f "$inner"
if [ "$rc" = 124 ] && [ -z "$left" ]; then echo "PASS: timeout reaped the session"; else echo "FAIL: rc=$rc leftovers: $left"; exit 1; fi
