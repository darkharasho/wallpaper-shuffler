#!/usr/bin/env bash
# Harness check: scripts/headless/run.sh selftest --x11 scripts/headless/selftest.sh
set -eu
xmessage -center hello &
xm=$!
sleep 1.5
/usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/a.png"
win=$(xdotool search --class xmessage | head -1)
eval "$(xdotool getwindowgeometry --shell "$win")"
# the `okay` button sits at about (+30, +47) inside the dialog
xdotool mousemove $((X + 30)) $((Y + 47)) click 1
sleep 1
if kill -0 "$xm" 2>/dev/null; then echo "FAIL: xmessage still running"; exit 1; fi
echo "PASS: xmessage exited"
