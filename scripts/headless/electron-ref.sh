#!/usr/bin/env bash
# Electron v2.2.0 reference with overflowing content (24 fixture images, isolated HOME):
#   scripts/headless/run.sh elref --x11 scripts/headless/electron-ref.sh
# Writes el-idle.png / el-hover.png (pointer over the scrollbar thumb) into $WS_OUT.
set -u
APP=${WS_ELECTRON_APPIMAGE:-$HOME/AppImages/wallpaper_shuffler.appimage}
T=$(mktemp -d)
D="$T/Pictures/Wallpapers/Double Screen"
mkdir -p "$D"
for i in $(seq 1 24); do
  magick -size 1600x900 gradient:"#$(printf %02x%02x%02x $((i * 9)) 80 $((255 - i * 9)))-#202020" "$D/wall$i.png"
done
HOME=$T "$APP" --appimage-extract-and-run --ozone-platform=x11 --no-sandbox >"$WS_OUT/electron.log" 2>&1 &
EPID=$!
sleep 8
/usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/el-idle.png"
xdotool mousemove 1371 300
sleep 0.5
/usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/el-hover.png"
kill "$EPID"
sleep 1
kill -9 "$EPID" 2>/dev/null
exit 0
