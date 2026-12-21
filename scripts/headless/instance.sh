#!/usr/bin/env bash
# Single instance + install handoff (Task 17):
#   scripts/headless/run.sh instance --x11 --plasma scripts/headless/instance.sh
# Needs target/release/wallpaper-shuffler. Private HOME, display, bus and runtime dir.
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
BIN="$ROOT/target/release/wallpaper-shuffler"
T=$(mktemp -d)
export HOME=$T
unset XDG_DATA_HOME XDG_CONFIG_HOME
mkdir -p "$T/.config" "$T/.cache"
trap 'rm -rf "$T"' EXIT
if [ -n "${DISPLAY:-}" ]; then unset WAYLAND_DISPLAY; fi
pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*"; }
mine() {
  local p
  for p in $(pgrep -f -- "$BIN --window"); do
    if tr '\0' '\n' <"/proc/$p/environ" 2>/dev/null | grep -qx "HOME=$T"; then echo "$p"; fi
  done
}

# APPIMAGE_EXIT_AFTER_INSTALL: exits 0 at once, before the socket or a window.
rt_before=$(ls "$XDG_RUNTIME_DIR" | sort | tr '\n' ' ')
APPIMAGE_EXIT_AFTER_INSTALL=true timeout 5 "$BIN" --window; rc=$?
[ "$rc" = 0 ] && pass "exit-after-install with --window exits 0 ($rc)" || fail "exit-after-install rc=$rc"
APPIMAGE_EXIT_AFTER_INSTALL=true timeout 5 "$BIN"; rc=$?
[ "$rc" = 0 ] && pass "exit-after-install exits 0 ($rc)" || fail "exit-after-install rc=$rc"
[ "$(ls "$XDG_RUNTIME_DIR" | sort | tr '\n' ' ')" = "$rt_before" ] && pass "no socket or lock created" || fail "runtime dir changed"
[ -z "$(mine)" ] && pass "no window" || fail "window started"
APPIMAGE_EXIT_AFTER_INSTALL= timeout 3 "$BIN" >/dev/null 2>&1 &
EMPTY=$!; sleep 1
kill -0 "$EMPTY" 2>/dev/null && pass "empty value does not exit" || fail "empty value exited"
kill "$EMPTY" 2>/dev/null; pkill -f -- "$BIN --window" -u "$(id -u)" -P "$EMPTY" 2>/dev/null
sleep 1; kill $(mine) 2>/dev/null; sleep 1

# Daemon with a window, then a second launch.
WALLPAPER_SHUFFLER_DEBUG_LOG=1 "$BIN" >"$WS_OUT/daemon.log" 2>&1 &
DAEMON=$!
sleep 3
n=$(mine | wc -l)
[ "$n" = 1 ] && pass "daemon opened one window" || fail "windows: $n"
"$BIN" >"$WS_OUT/second1.log" 2>&1; rc=$?
[ "$rc" = 0 ] && pass "second launch exits 0" || fail "second launch rc=$rc"
sleep 1
n=$(mine | wc -l)
[ "$n" = 1 ] && pass "still one --window process" || fail "windows after second launch: $n"
grep -q "Activate" "$WS_OUT/daemon.log" && pass "daemon sent Activate to the window" || fail "no Activate in daemon log"
# Close the window (X button), then launch again: a window appears.
# Close through the window manager (Alt+F4 on the focused window), not by screen position.
W=$(xdotool search --pid "$(mine | head -1)" 2>/dev/null | tail -1)
xdotool windowfocus "$W" 2>/dev/null; xdotool key --window "$W" alt+F4; sleep 1.5
[ -z "$(mine)" ] && true || { xdotool mousemove 1352 24 click 1; sleep 1.5; echo "note: alt+F4 did not close, clicked the titlebar X"; }
[ -z "$(mine)" ] && pass "window closed" || fail "window still open"
kill -0 "$DAEMON" 2>/dev/null && pass "daemon still up (tray)" || fail "daemon gone"
"$BIN" >"$WS_OUT/second2.log" 2>&1; rc=$?
sleep 3
[ "$rc" = 0 ] && pass "second launch exits 0 ($rc)" || fail "second launch rc=$rc"
n=$(mine | wc -l)
[ "$n" = 1 ] && pass "a window appears after the second launch" || fail "windows: $n"
/usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/reopened.png"
kill $(mine) 2>/dev/null
kill "$DAEMON" 2>/dev/null
