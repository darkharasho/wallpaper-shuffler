#!/usr/bin/env bash
# Sidebar comparison (Task 13). One app per session:
#   WS_APP=electron scripts/headless/run.sh side-el --x11 --plasma scripts/headless/sidebar.sh
#   WS_APP=rust     scripts/headless/run.sh side-rs --plasma scripts/headless/sidebar.sh          # Wayland idle shots
#   WS_APP=rust     scripts/headless/run.sh side-rx --x11 --plasma scripts/headless/sidebar.sh    # xdotool states
# Env: WS_COUNT=<n fixture images, default 24> (0 = empty library),
#      WS_SEED=applied|empty (default applied), WS_ROT=on|off (auto-rotate, default off),
#      WS_ACTIONS=0|1 (run the xdotool part when DISPLAY is set, default 1).
# Coordinates are for the 1380x920 window (Electron origin); Rust under Xwayland draws ~2 px right.
set -u
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="$ROOT/target/release/wallpaper-shuffler"
APP=${WS_ELECTRON_APPIMAGE:-$HOME/AppImages/wallpaper_shuffler.appimage}
T=$(mktemp -d)
D="$T/Pictures/Wallpapers/Double Screen"
mkdir -p "$D" "$T/.config/wallpaper-shuffler" "$T/.cache/wallpaper-shuffler"
for i in $(seq 1 ${WS_COUNT:-24}); do
  magick -size 1600x900 gradient:"#$(printf %02x%02x%02x $((i * 9)) 80 $((255 - i * 9)))-#202020" \
    -gravity center -pointsize 120 -fill white -annotate 0 "$i" "$D/wall$i.png"
done
ROT=false; [ "${WS_ROT:-off}" = on ] && ROT=true
if [ "${WS_SEED:-applied}" = applied ]; then
  NOW=$(( $(date +%s) * 1000 - 3600000 ))
  cat >"$T/.config/wallpaper-shuffler/config.json" <<JSON
{"wallpaperDir":"$D","autoRotate":$ROT,"intervalMinutes":30,"lastAppliedPath":"$D/wall${WS_ACTIVE:-5}.png","lastAppliedAt":$NOW}
JSON
  cat >"$T/.cache/wallpaper-shuffler/active-state.json" <<JSON
{"sourcePath":"$D/wall${WS_ACTIVE:-5}.png","outputFiles":[],"currentWallpaperUri":"file://$D/wall${WS_ACTIVE:-5}.png","appliedAt":$NOW}
JSON
else
  cat >"$T/.config/wallpaper-shuffler/config.json" <<JSON
{"wallpaperDir":"$D","autoRotate":$ROT,"intervalMinutes":30}
JSON
fi
SHOT() { /usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/$1.png"; }
if [ "${WS_APP:-rust}" = electron ]; then
  HOME=$T "$APP" --appimage-extract-and-run --ozone-platform=x11 --no-sandbox >"$WS_OUT/app.log" 2>&1 &
  PID=$!
  sleep 9
else
  if [ -n "${DISPLAY:-}" ]; then unset WAYLAND_DISPLAY; fi
  HOME=$T WALLPAPER_SHUFFLER_FAKE_UPDATES=1 "$BIN" >"$WS_OUT/app.log" 2>&1 &
  PID=$!
  sleep 5
fi
SHOT idle
if [ -n "${DISPLAY:-}" ] && [ "${WS_ACTIONS:-1}" = 1 ]; then
  if [ -n "${WS_STEPS:-}" ]; then . "$WS_STEPS"; fi
fi
kill "$PID" 2>/dev/null
sleep 1
kill -9 "$PID" 2>/dev/null
echo "HOME was $T" >>"$WS_OUT/app.log"
exit 0
