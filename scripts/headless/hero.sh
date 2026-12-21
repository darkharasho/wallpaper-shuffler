#!/usr/bin/env bash
# Hero / buttons / status comparison (Task 12). One app per session:
#   WS_APP=electron scripts/headless/run.sh hero-el --x11 --plasma scripts/headless/hero.sh
#   WS_APP=rust     scripts/headless/run.sh hero-rs --plasma scripts/headless/hero.sh          # Wayland
#   WS_APP=rust     scripts/headless/run.sh hero-rx --x11 --plasma scripts/headless/hero.sh    # xdotool states
# Shots go to $WS_OUT. The xdotool part (hover, clicks, status) runs only when DISPLAY is set.
# Needs target/release/wallpaper-shuffler (rust) or ~/AppImages/wallpaper_shuffler.appimage (electron).
set -u
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="$ROOT/target/release/wallpaper-shuffler"
APP=${WS_ELECTRON_APPIMAGE:-$HOME/AppImages/wallpaper_shuffler.appimage}
T=$(mktemp -d)
D="$T/Pictures/Wallpapers/Double Screen"
mkdir -p "$D" "$T/.config" "$T/.cache"
for i in $(seq 1 24); do
  magick -size 1600x900 gradient:"#$(printf %02x%02x%02x $((i * 9)) 80 $((255 - i * 9)))-#202020" "$D/wall$i.png"
done
SHOT() { /usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/$1.png"; }
if [ "${WS_APP:-rust}" = electron ]; then
  HOME=$T "$APP" --appimage-extract-and-run --ozone-platform=x11 --no-sandbox >"$WS_OUT/app.log" 2>&1 &
  PID=$!
  sleep 8
else
  if [ -n "${DISPLAY:-}" ]; then unset WAYLAND_DISPLAY; fi
  HOME=$T WALLPAPER_SHUFFLER_FAKE_UPDATES=1 "$BIN" >"$WS_OUT/app.log" 2>&1 &
  PID=$!
  sleep 4
fi
SHOT idle
if [ -n "${DISPLAY:-}" ]; then
  # Button centres (1380x920 window): Choose Folder, Refresh Library, Shuffle Now.
  BX=${WS_BX:-1051}; BY=${WS_BY:-103}
  RX=${WS_RX:-1160}; SX=${WS_SX:-1280}
  xdotool mousemove 5 500; sleep 0.3
  xdotool mousemove "$SX" "$BY"; sleep 0.5; SHOT hover-primary
  xdotool mousemove "$BX" "$BY"; sleep 0.5; SHOT hover-secondary
  xdotool mousemove "$RX" "$BY"; sleep 0.5; SHOT hover-ghost
  xdotool mousemove 5 500; sleep 0.3; xdotool mousemove "${WS_PX:-296}" 22; sleep 0.3; xdotool mousemove "${WS_PX:-296}" 24; sleep 2.0; SHOT hover-pill
  # Refresh -> success status.
  xdotool mousemove "$RX" "$BY" click 1; sleep 0.8; SHOT status-success
  sleep 4.5; SHOT status-gone
  # Empty the folder, Shuffle -> error status.
  rm -f "$D"/*.png
  xdotool mousemove "$RX" "$BY" click 1; sleep 1.5
  xdotool mousemove "$SX" "$BY" click 1; sleep 0.8; SHOT status-error
  sleep 4.5; SHOT status-error-gone
fi
kill "$PID" 2>/dev/null
sleep 1
kill -9 "$PID" 2>/dev/null
exit 0
