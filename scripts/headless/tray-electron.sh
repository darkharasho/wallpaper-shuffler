#!/usr/bin/env bash
# v2.2.0 tray reference (Task 16): scripts/headless/run.sh trayel --x11 --plasma scripts/headless/tray-electron.sh
# Isolated HOME; the Electron AppImage registers with the fake watcher. Writes layout-electron.txt.
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP=${WS_ELECTRON_APPIMAGE:-$HOME/AppImages/wallpaper_shuffler.appimage}
SNI="/usr/bin/python3 -I $HERE/sni.py"
T=$(mktemp -d)
D="$T/Pictures/Wallpapers/Double Screen"
mkdir -p "$D" "$T/.config/wallpaper-shuffler"
for i in 1 2 3; do magick -size 1600x900 gradient:"#$((i * 3))0a0f0-#202020" "$D/wall$i.png"; done
echo '{"autoRotate":true}' >"$T/.config/wallpaper-shuffler/config.json"
HOME=$T "$APP" --appimage-extract-and-run --ozone-platform=x11 --no-sandbox >"$WS_OUT/electron.log" 2>&1 &
EPID=$!
for _ in $(seq 40); do $SNI props >"$WS_OUT/props-electron.txt" 2>/dev/null && break; sleep 1; done
cat "$WS_OUT/props-electron.txt"
$SNI layout | tee "$WS_OUT/layout-electron.txt"
$SNI event "Pause rotation"; sleep 1
echo "after Pause:"; $SNI layout | sed -n 3p
$SNI event "Quit"; sleep 2
pkill -TERM -P $EPID 2>/dev/null; kill $EPID 2>/dev/null
exit 0
