#!/usr/bin/env bash
# Autostart reconcile + hidden desktop entry (Task 16), with a simulated AppImage launch
# (APPIMAGE/APPDIR set, binary copied inside APPDIR) under an isolated HOME:
#   scripts/headless/run.sh trayai --x11 --plasma scripts/headless/tray-appimage.sh
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
SNI="/usr/bin/python3 -I $HERE/sni.py"
T=$(mktemp -d)
export HOME=$T
unset XDG_DATA_HOME XDG_CONFIG_HOME
mkdir -p "$T/mnt/usr/bin" "$T/AppImages" "$T/.config/wallpaper-shuffler"
cp "$ROOT/target/release/wallpaper-shuffler" "$T/mnt/usr/bin/wallpaper-shuffler"
IMG="$T/AppImages/Wallpaper-Shuffler-3.0.0-linux-x86_64.AppImage"
if [ -n "${DISPLAY:-}" ]; then unset WAYLAND_DISPLAY; fi
pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*"; }
APPDIR="$T/mnt" APPIMAGE="$IMG" "$T/mnt/usr/bin/wallpaper-shuffler" --hidden >"$WS_OUT/daemon.log" 2>&1 &
D=$!
sleep 3
A="$T/.config/autostart/wallpaper-shuffler.desktop"
echo "--- autostart at boot (config default: on)"
cat "$A"
grep -qx "Exec=$IMG --hidden" "$A" && pass "autostart Exec is the AppImage + --hidden" || fail "Exec line"
grep -qx "Icon=$T/.config/wallpaper-shuffler/icon.png" "$A" && pass "autostart icon is the stable icon" || fail "Icon line"
cmp -s "$ROOT/assets/logo.png" "$T/.config/wallpaper-shuffler/icon.png" && pass "stable icon = embedded logo" || fail "stable icon"
echo "--- desktop entry"
E="$T/.local/share/applications/wallpaper-shuffler.desktop"
cat "$E"
ls "$T"/.local/share/icons/hicolor/*/apps/
echo "--- toggle Start on login off, on"
$SNI event "Start on login"; sleep 1
[ ! -e "$A" ] && pass "entry removed" || fail "entry still there"
$SNI layout | sed -n 5p
$SNI event "Start on login"; sleep 1
[ -e "$A" ] && pass "entry rewritten" || fail "entry missing"
kill $D 2>/dev/null
echo "--- plain (non-AppImage) run leaves both untouched"
T2=$(mktemp -d); mkdir -p "$T2/.config/wallpaper-shuffler"
HOME=$T2 "$ROOT/target/release/wallpaper-shuffler" --hidden >"$WS_OUT/daemon2.log" 2>&1 &
D2=$!
sleep 3
ls -A "$T2/.config" "$T2/.local/share/applications" 2>&1 | head
kill $D2 2>/dev/null
exit 0
