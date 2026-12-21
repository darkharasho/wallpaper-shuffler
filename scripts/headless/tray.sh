#!/usr/bin/env bash
# Tray check (Task 16): scripts/headless/run.sh tray --x11 --plasma scripts/headless/tray.sh
# Needs target/release/wallpaper-shuffler. fake-plasma provides the StatusNotifierWatcher and a
# notification server (notifications.log). Everything runs under an isolated HOME on the
# private session bus.  TRAY_MODE=mem runs the 5-cycle + 60 s memory measurement instead.
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
BIN="$ROOT/target/release/wallpaper-shuffler"
SNI="/usr/bin/python3 -I $HERE/sni.py"
T=$(mktemp -d)
export HOME=$T
unset XDG_DATA_HOME XDG_CONFIG_HOME
D="$T/Pictures/Wallpapers/Double Screen"
mkdir -p "$D" "$T/.config/wallpaper-shuffler" "$T/.cache"
for i in $(seq 1 8); do
  magick -size 1600x900 gradient:"#$(printf %02x%02x%02x $((i * 25)) 80 $((255 - i * 25)))-#202020" "$D/wall$i.png"
done
echo '{"autoRotate":true}' >"$T/.config/wallpaper-shuffler/config.json"
if [ -n "${DISPLAY:-}" ]; then unset WAYLAND_DISPLAY; fi
dbus-monitor --session "interface='org.freedesktop.Notifications'" >"$WS_OUT/notify.log" 2>&1 &
MON=$!
sleep 0.5
HOME=$T "$BIN" --hidden >"$WS_OUT/daemon.log" 2>&1 &
DAEMON=$!
sleep 2
mine() {
  local p
  for p in $(pgrep -f -- "$BIN --window"); do
    if tr '\0' '\n' <"/proc/$p/environ" 2>/dev/null | grep -qx "HOME=$T"; then echo "$p"; fi
  done
}
count_windows() { mine | wc -l; }
notifs() { grep -c 'member=Notify' "$WS_OUT/notify.log"; }
pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*"; }
close_x() { xdotool mousemove 1352 24 click 1; }
mem() { /usr/bin/awk '/^(Pss|SwapPss):/{s+=$2} END{print s+0}' "/proc/$1/smaps_rollup"; }

if [ "${TRAY_MODE:-}" = mem ]; then
  for i in 1 2 3 4 5; do
    $SNI activate; sleep 3
    [ "$(count_windows)" = 1 ] || fail "cycle $i: windows=$(count_windows)"
    close_x; sleep 2
  done
  echo "cycles done; windows=$(count_windows); sleeping 60 s"
  sleep 60
  echo "daemon PSS+SwapPss kB: $(mem $DAEMON)"
  /usr/bin/awk '/^(Pss|SwapPss|Rss):/' "/proc/$DAEMON/smaps_rollup"
  echo "libvulkan maps: $(grep -c libvulkan /proc/$DAEMON/maps)"
  echo "threads: $(ls /proc/$DAEMON/task | wc -l)"
  kill $MON $DAEMON 2>/dev/null
  exit 0
fi

echo "--- registration"
[ "$(count_windows)" = 0 ] && pass "--hidden: no window at boot" || fail "--hidden opened a window"
$SNI props
echo "--- layout"
$SNI layout | tee "$WS_OUT/layout-rust.txt"
echo "--- activate"
$SNI activate; sleep 3
[ "$(count_windows)" = 1 ] && pass "Activate opened one window" || fail "windows=$(count_windows)"
$SNI activate; sleep 1.5
[ "$(count_windows)" = 1 ] && pass "second Activate: still one window" || fail "windows=$(count_windows)"
/usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/win1.png"
# Window memory: search text and scroll survive close-to-tray.
xdotool mousemove 1210 242 click 1; sleep 0.3
xdotool type --delay 80 "wall"; sleep 0.5
xdotool mousemove 1000 150; sleep 0.4
/usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/mem-search-before.png"
xdotool mousemove 700 600; for _ in 1 2 3; do xdotool click 5; sleep 0.1; done
xdotool mousemove 1000 150; sleep 0.6
/usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/mem-before.png"

echo "--- close to tray"
close_x; sleep 2
[ -z "$(mine)" ] && pass "window process exited" || fail "window still running"
kill -0 $DAEMON 2>/dev/null && pass "daemon stays" || fail "daemon exited"
sleep 0.5
echo "Notify calls: $(notifs)"; cat "$WS_OUT/notifications.log"
$SNI activate; sleep 3
xdotool mousemove 1000 150; sleep 0.5
/usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/mem-after.png"
xdotool mousemove 700 600; for _ in 1 2 3 4 5 6; do xdotool click 4; sleep 0.1; done
xdotool mousemove 1000 150; sleep 0.6
/usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/mem-search-after.png"
cmp -s "$WS_OUT/mem-before.png" "$WS_OUT/mem-after.png" && pass "scroll restored (screenshots identical)" || fail "scroll differs"
# The focused field's caret blinks, so compare everything but the search box row.
sd=$(magick compare -metric AE "$WS_OUT/mem-search-before.png[1380x640+0+280]" "$WS_OUT/mem-search-after.png[1380x640+0+280]" null: 2>&1 | awk "{print \$1}")
sb=$(magick compare -metric AE "$WS_OUT/mem-search-before.png[300x60+1000+215]" "$WS_OUT/mem-search-after.png[300x60+1000+215]" null: 2>&1 | awk "{print \$1}")
[ "$sd" = 0 ] && pass "filtered gallery restored (differing pixels: $sd; search box differing pixels: $sb)" || fail "gallery differs ($sd)"
close_x; sleep 2
echo "Notify calls after second close: $(notifs)"
echo "daemon PSS+SwapPss kB: $(mem $DAEMON); libvulkan maps: $(grep -c libvulkan /proc/$DAEMON/maps)"
grep hasShownTrayHint "$T/.config/wallpaper-shuffler/config.json"

echo "--- pause rotation follows into the window"
$SNI activate; sleep 3
/usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/rot-on.png"
$SNI event "Pause rotation"; sleep 1
$SNI layout | sed -n 3p
/usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/rot-off.png"
grep autoRotate "$T/.config/wallpaper-shuffler/config.json"
$SNI event "Resume rotation"; sleep 1
$SNI layout | sed -n 3p
$SNI event "Start on login"; sleep 1
$SNI layout | sed -n 5p
grep autostart "$T/.config/wallpaper-shuffler/config.json"
ls "$T/.config/autostart" 2>&1 | head -2   # not an AppImage: untouched
$SNI event "Shuffle now"; sleep 1.5
echo "--- quit"
$SNI event "Quit"; sleep 2
kill -0 $DAEMON 2>/dev/null && fail "daemon alive after Quit" || pass "daemon exited on Quit"
[ -z "$(mine)" ] && pass "window exited on Quit" || fail "window outlived Quit"
kill $MON 2>/dev/null
exit 0
