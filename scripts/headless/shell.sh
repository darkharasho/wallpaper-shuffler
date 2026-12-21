#!/usr/bin/env bash
# Window shell check (Task 11): scripts/headless/run.sh shell --plasma scripts/headless/shell.sh
# (add --x11 for the Xwayland variant). Needs target/release/wallpaper-shuffler.
set -u
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="$ROOT/target/release/wallpaper-shuffler"
T=$(mktemp -d)
export HOME=$T
mkdir -p "$T/.config" "$T/.cache"
# Timer-driven shots use the daemon's start as t=0.
# With --x11 (DISPLAY set) the window must be an X11 client so xdotool can drive it: hide the
# Wayland socket from the daemon (and so from the window process it spawns).
if [ -n "${DISPLAY:-}" ]; then unset WAYLAND_DISPLAY; fi
HOME=$T WALLPAPER_SHUFFLER_FAKE_UPDATES=1 "$BIN" >"$WS_OUT/daemon.log" 2>&1 &
DAEMON=$!
t0=$(date +%s.%N)
# Window processes started by this script (own HOME), never the owner's.
mine() {
  local p
  for p in $(pgrep -f -- "$BIN --window"); do
    if tr '\0' '\n' <"/proc/$p/environ" 2>/dev/null | grep -qx "HOME=$T"; then echo "$p"; fi
  done
}
shot() {  # shot <seconds after start> <name>
  local now wait
  now=$(date +%s.%N)
  wait=$(echo "$1 - ($now - $t0)" | bc -l)
  if [ "$(echo "$wait > 0" | bc -l)" = 1 ]; then sleep "$wait"; fi
  /usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/$2.png"
}
shot 2.0 s1
shot 3.3 s2
shot 4.0 s3
shot 5.3 s4
shot 6.5 s5
shot 8.5 s6
echo "daemon pid $DAEMON; window processes:"
echo "$(mine)"

if [ -n "${DISPLAY:-}" ]; then
  # Hover states (pill at about x=300, close button at 1352).
  xdotool mousemove 1352 24; sleep 0.4
  /usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/hover-close.png"
  xdotool mousemove 1316 24; sleep 0.4
  /usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/hover-max.png"
  # X11 variant: close via the titlebar X, the daemon must survive, a second launch reopens.
  xdotool mousemove $((1380 - 12 - 16)) 24 click 1
  sleep 1.5
  if [ -n "$(mine)" ]; then echo "FAIL: window process still running after close"; else echo "PASS: window process exited"; fi
  # With the tray (Task 16) the daemon stays after the window closes; without one it exits; with a tray it
  # must stay up and a second launch must open a new window.
  if kill -0 "$DAEMON" 2>/dev/null; then echo "daemon still running after close (tray present)"; else echo "daemon exited with the window (no tray)"; fi
  /usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/closed.png"
  HOME=$T WALLPAPER_SHUFFLER_FAKE_UPDATES=1 "$BIN" >"$WS_OUT/second.log" 2>&1 &
  SECOND=$!
  sleep 3
  if [ -n "$(mine)" ]; then echo "PASS: a fresh launch opens a window"; else echo "FAIL: no window after a fresh launch"; fi
  /usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/reopened.png"
  # With a tray the first daemon is still the primary (the second launch only forwards Show to it
  # and exits); without one the second launch is the new primary.
  kill -0 "$DAEMON" 2>/dev/null || DAEMON=$SECOND
fi
# kill -9 the daemon: the window process must exit within 1 s.
if [ -n "$(mine)" ]; then
  kill -9 "$DAEMON"
  sleep 1
  if [ -n "$(mine)" ]; then echo "FAIL: window outlived the daemon"; else echo "PASS: window exited within 1s of daemon kill -9"; fi
fi
kill $(mine) 2>/dev/null
kill "$DAEMON" 2>/dev/null
exit 0
