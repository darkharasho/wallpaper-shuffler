#!/usr/bin/env bash
# Large-library check (Task 14): 1000 fixture images, window-open memory after scrolling top to
# bottom, and the close / re-show memory of the filter text and scroll position.
#   FIXTURES=/tmp/ws-fixtures-1000 cargo test --release --lib make_fixtures -- --ignored
#   FIXTURES=/tmp/ws-fixtures-1000 scripts/headless/run.sh big --x11 --plasma scripts/headless/big.sh
# Writes big-top/mid/bottom/reshow.png and mem.txt into $WS_OUT. Uses WALLPAPER_SHUFFLER_KEEP_ALIVE
# so the daemon survives the window closing (no tray yet).
set -u
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="$ROOT/target/release/wallpaper-shuffler"
FIX=${FIXTURES:?set FIXTURES}
T=$(mktemp -d)
mkdir -p "$T/.config/wallpaper-shuffler" "$T/.cache/wallpaper-shuffler"
echo "{\"wallpaperDir\":\"$FIX\",\"autoRotate\":false,\"intervalMinutes\":30}" >"$T/.config/wallpaper-shuffler/config.json"
SHOT() { /usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/$1.png"; }
DX=${WS_DX:-2}
unset WAYLAND_DISPLAY
RUST_LOG=${RUST_LOG:-info,wgpu_hal=info,wgpu_core=info} HOME=$T WALLPAPER_SHUFFLER_KEEP_ALIVE=1 "$BIN" >"$WS_OUT/app.log" 2>&1 &
DPID=$!
mine() { for p in $(pgrep -f "wallpaper-shuffler --window"); do tr '\0' '\n' <"/proc/$p/environ" 2>/dev/null | grep -qx "HOME=$T" && echo "$p"; done; }
TH="$T/.cache/wallpaper-shuffler/thumbnails"
for _ in $(seq 240); do
  [ "$(ls "$TH" 2>/dev/null | wc -l)" -ge 1000 ] && break
  sleep 1
done
echo "thumbnails: $(ls "$TH" 2>/dev/null | wc -l)" | tee "$WS_OUT/mem.txt"
sleep 2
WPID=$(mine | head -1)
echo "daemon=$DPID window=$WPID" | tee -a "$WS_OUT/mem.txt"
M() { xdotool mousemove $(($1 + DX)) "$2"; }
MEM() {
  echo "== $1" | tee -a "$WS_OUT/mem.txt"
  bash "$ROOT/scripts/headless/mem.sh" "$DPID" "$WPID" | tee -a "$WS_OUT/mem.txt"
  # PSS of the window by mapping (kB): anon/[heap] = CPU copies, /dev/dri or nvidia = GPU side.
  awk '/^[0-9a-f]+-[0-9a-f]+ /{n=$6; if(n=="")n="[anon]"} /^Pss:/{p[n]+=$2} END{for(k in p)print p[k],k}' "/proc/$WPID/smaps" \
    | sort -rn | head -8 | sed 's/^/   smaps /' | tee -a "$WS_OUT/mem.txt"
}
M 700 600; sleep 1
SHOT big-top; MEM top
xdotool click --repeat 200 --delay 20 5; sleep 1.5; SHOT big-mid; MEM mid
xdotool click --repeat 3500 --delay 3 5; sleep 4; SHOT big-bottom; MEM bottom
xdotool click --repeat 600 --delay 20 4; sleep 2; xdotool click --repeat 3500 --delay 3 5; sleep 4; SHOT big-bottom-again; MEM bottom-again
echo "adapter (Vulkan drivers mapped / render nodes open): $(grep -aoE '[a-z_]*(nvidia|radeon|intel|lvp|llvmpipe|lavapipe|virtio)[a-z_0-9.]*\.so' /proc/$WPID/maps | sort -u | tr '\n' ' ') / $(ls -l /proc/$WPID/fd 2>/dev/null | grep -oE '/dev/(dri|nvidia)[a-zA-Z0-9/]*' | sort -u | tr '\n' ' ')" | tee -a "$WS_OUT/mem.txt"
# Tab from the search box through 60 cards: focus must scroll the page along (no wrap).
M 700 600; xdotool click --repeat 3500 --delay 3 4; sleep 3
M 1206 242; sleep 0.3; xdotool click 1; sleep 0.3
for _ in $(seq 60); do xdotool key Tab; sleep 0.08; done; sleep 1.5; SHOT tab-60
# Filter text + scroll position survive a close / re-show: scroll to the top, type a filter,
# scroll a little, wait for the wheel events to drain, then close.
M 700 600; xdotool click --repeat 1500 --delay 5 4; sleep 4
M 1206 242; sleep 0.3; xdotool click 1; sleep 0.3
xdotool type --delay 60 "wall00"; sleep 2
M 700 600; xdotool click --repeat 40 --delay 30 5; sleep 4; SHOT before-close
M 1351 24; xdotool click 1; sleep 3
echo "window after close: $(mine | wc -l) daemon alive: $(kill -0 $DPID 2>/dev/null && echo yes || echo no)" | tee -a "$WS_OUT/mem.txt"
HOME=$T "$BIN" >>"$WS_OUT/app.log" 2>&1 &
sleep 6; SHOT reshow
WPID=$(mine | head -1)
MEM reshow
kill "$DPID" 2>/dev/null; sleep 1; kill -9 "$DPID" 2>/dev/null
echo "HOME was $T" >>"$WS_OUT/app.log"
exit 0
