#!/usr/bin/env bash
# Fidelity captures (Task 15). One app per session, several states per session:
#   WS_APP=electron WS_STATES="empty full ..." scripts/headless/run.sh fid-el --x11 --plasma scripts/headless/fidelity.sh
#   WS_APP=rust     WS_STATES="..."            scripts/headless/run.sh fid-rw --plasma scripts/headless/fidelity.sh        # Wayland
#   WS_APP=rust     WS_STATES="..."            scripts/headless/run.sh fid-rx --x11 --plasma scripts/headless/fidelity.sh  # xdotool (WS_DX=2)
# States: empty full bottom search search-none rotate nodeps updates hover popup error (probe = wheel steps).
# Every Electron state parks the pointer on empty space first (it starts over a card).
# Compare: Rust under Xwayland draws ~2 px right (WS_DX=2); shift it left 2 px before `magick compare`.
# Every state starts a fresh app on a fresh isolated HOME (/tmp/wsfid-<state>) and writes <state>*.png into $WS_OUT.
set -u
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
HERE="$ROOT/scripts/headless"
BIN="$ROOT/target/release/wallpaper-shuffler"
APP=${WS_ELECTRON_APPIMAGE:-$HOME/AppImages/wallpaper_shuffler.appimage}
DX=${WS_DX:-0}
M() { xdotool mousemove $(($1 + DX)) "$2"; }
SHOT() { /usr/bin/python3 -I "$WS_SHOT" "$WS_OUT/$1.png"; }
PID=""; T=""; D=""; PORT=""

mkfix() { # <count>: 6 "sunset-N" images then "wall-N"
  for i in $(seq 1 "$1"); do
    if [ "$i" -le 6 ]; then n="sunset-$i"; else n="wall-$i"; fi
    magick -size 1600x900 gradient:"#$(printf %02x%02x%02x $((i * 9)) 80 $((255 - i * 9)))-#202020" \
      -gravity center -pointsize 120 -fill white -annotate 0 "$i" "$D/$n.png"
  done
}

seed() { # <count> <applied 0|1> <rotate true|false>
  # Same path and times in every run, so both apps print identical paths and dates (and no
  # real home path ever reaches a screenshot).
  T=/tmp/wsfid-$name
  rm -rf "$T"
  D="$T/Pictures/Wallpapers/Double Screen"
  mkdir -p "$D" "$T/.config/wallpaper-shuffler" "$T/.cache/wallpaper-shuffler"
  mkfix "$1"
  touch -d "2026-12-01 12:00" "$D"/* 2>/dev/null
  if [ "$2" = 1 ]; then
    NOW=$(( $(date -d "2026-12-20 10:00" +%s) * 1000 ))
    [ "$3" = true ] && NOW=$(( $(date +%s) * 1000 - 600000 ))
    echo "{\"wallpaperDir\":\"$D\",\"autoRotate\":$3,\"intervalMinutes\":30,\"lastAppliedPath\":\"$D/wall-9.png\",\"lastAppliedAt\":$NOW}" >"$T/.config/wallpaper-shuffler/config.json"
    echo "{\"sourcePath\":\"$D/wall-9.png\",\"outputFiles\":[],\"currentWallpaperUri\":\"file://$D/wall-9.png\",\"appliedAt\":$NOW}" >"$T/.cache/wallpaper-shuffler/active-state.json"
  else
    echo "{\"wallpaperDir\":\"$D\",\"autoRotate\":$3,\"intervalMinutes\":30}" >"$T/.config/wallpaper-shuffler/config.json"
  fi
}

free_port() { /usr/bin/python3 -I -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1])'; }

# start_app <name> [nodeps]; sets PID (and PORT for Electron). Electron: waits until its fake
# update flow has finished (pill "Restart to update"); Rust: waits 8 s.
start_app() {
  local name=$1 nodeps=${2:-}
  START=$(date +%s.%N)
  if [ "${WS_APP:-rust}" = electron ]; then
    PORT=$(free_port)
    local path=$PATH
    if [ -n "$nodeps" ]; then
      mkdir -p "$T/nobin"
      for f in /usr/bin/*; do b=${f##*/}; [ "$b" = magick ] || ln -s "$f" "$T/nobin/$b"; done
      path="$T/nobin"
    fi
    HOME=$T PATH=$path WALLPAPER_SHUFFLER_FAKE_UPDATES=1 "$APP" --appimage-extract-and-run --ozone-platform=x11 \
      --no-sandbox --remote-debugging-port="$PORT" >"$WS_OUT/$name.app.log" 2>&1 &
    PID=$!
    if [ "${NOWAIT:-}" != 1 ]; then
      # the listener must belong to our process tree (HOME=$T), never someone else's
      for _ in $(seq 100); do
        lp=$(ss -ltnpH "sport = :$PORT" 2>/dev/null | sed -n 's/.*pid=\([0-9]*\).*/\1/p' | head -1)
        [ -n "$lp" ] && break; sleep 0.2
      done
      if ! tr '\0' '\n' <"/proc/${lp:-0}/environ" 2>/dev/null | grep -qx "HOME=$T"; then echo "CDP port $PORT is not ours" >&2; exit 1; fi
      node "$HERE/cdp-pill.mjs" "$PORT" wait "Restart to update" 40 >>"$WS_OUT/$name.cdp.log" 2>&1
      sleep 1
    fi
  else
    if [ -n "${DISPLAY:-}" ]; then unset WAYLAND_DISPLAY; fi
    HOME=$T WALLPAPER_SHUFFLER_FAKE_UPDATES=1 "$BIN" >"$WS_OUT/$name.app.log" 2>&1 &
    PID=$!
    [ "${NOWAIT:-}" = 1 ] || sleep 8
  fi
}

stop_app() {
  kill "$PID" 2>/dev/null; sleep 1; kill -9 "$PID" 2>/dev/null
  # Electron children / Rust window of this HOME
  for p in $(pgrep -s "$(ps -o sid= -p $$ | tr -d ' ')"); do
    [ "$p" = $$ ] && continue
    if [ -r "/proc/$p/environ" ] && tr '\0' '\n' <"/proc/$p/environ" 2>/dev/null | grep -qx "HOME=$T"; then kill -9 "$p" 2>/dev/null; fi
  done
  echo "$name HOME was $T" >>"$WS_OUT/homes.log"
  wait 2>/dev/null
}

# The virtual pointer starts mid-window (over a card); park it on empty space.
park() { if [ -n "${DISPLAY:-}" ]; then xdotool mousemove 5 500; sleep 0.5; fi; }

for name in ${WS_STATES:?}; do
  case $name in
    empty)  seed 0 0 false; start_app $name; park; SHOT $name ;;
    full)   seed 24 1 false; start_app $name; park; SHOT $name ;;
    search)
      seed 24 1 false; start_app $name
      M 1206 242; sleep 0.4; xdotool click 1; sleep 0.3
      xdotool type --delay 80 "sunset"; sleep 1; M 1000 800; sleep 0.4; SHOT $name ;;
    search-none)
      seed 24 1 false; start_app $name
      M 1206 242; sleep 0.4; xdotool click 1; sleep 0.3
      xdotool type --delay 80 "zzz"; sleep 1; M 1000 800; sleep 0.4; SHOT $name ;;
    rotate) seed 24 1 true; start_app $name; park; SHOT $name ;;
    nodeps)
      seed 24 1 false; start_app $name nodeps; park; SHOT $name
      if [ -n "${DISPLAY:-}" ]; then
        M 700 600; xdotool click --repeat 12 --delay 80 5; sleep 1.2; M 5 500; sleep 0.4; SHOT $name-bottom
      fi ;;
    bottom)
      seed 24 1 false; start_app $name; park
      M 700 600; xdotool click --repeat 12 --delay 80 5; sleep 1.2; M 5 500; sleep 0.4; SHOT $name ;;
    updates)
      seed 24 1 false
      if [ "${WS_APP:-rust}" = electron ]; then
        NOWAIT=1 start_app $name
        for _ in $(seq 100); do
          lp=$(ss -ltnpH "sport = :$PORT" 2>/dev/null | sed -n 's/.*pid=\([0-9]*\).*/\1/p' | head -1)
          [ -n "$lp" ] && break; sleep 0.2
        done
        tr '\0' '\n' <"/proc/${lp:-0}/environ" 2>/dev/null | grep -qx "HOME=$T" || { echo "CDP port not ours" >&2; exit 1; }
        park
        node "$HERE/cdp-pill.mjs" "$PORT" watch "$WS_SHOT" "$WS_OUT/$name" "Checking..." "Downloading..." "57%" "Restart to update" >"$WS_OUT/$name.cdp.log" 2>&1
      else
        NOWAIT=1 start_app $name
        for t in 3.3 4.0 5.3 6.5; do
          now=$(date +%s.%N); sleep "$(echo "$START + $t - $now" | bc -l | sed 's/^-.*/0/')"
          SHOT "$name-$t"
        done
      fi ;;
    hover)
      seed 24 1 false; start_app $name
      xdotool mousemove 5 500; sleep 0.3
      M 732 420; sleep 0.8; SHOT hover-card
      M 1280 103; sleep 0.6; SHOT hover-primary
      M 1350 24; sleep 0.6; SHOT hover-close ;;
    probe)
      seed 24 1 false; start_app $name
      M 700 600; xdotool click 5; sleep 1.2; SHOT probe-1
      xdotool click 5; sleep 1.2; SHOT probe-2
      xdotool click --repeat 3 --delay 100 5; sleep 1.2; SHOT probe-5 ;;
    popup)
      seed 24 1 false; start_app $name
      xdotool mousemove 5 500; sleep 0.3
      M 100 737; xdotool click 1; sleep 0.3; M 300 737; sleep 0.6; SHOT popup-number
      M 1206 242; xdotool click 1; sleep 0.3; xdotool type --delay 80 "wall"; sleep 0.5; M 1250 242; sleep 0.5; SHOT popup-search-clear
      M 296 22; sleep 0.3; M 296 24; sleep 2.2; SHOT popup-pill-tooltip
      xdotool key ctrl+a BackSpace; M 700 600; xdotool click --repeat 3 --delay 100 5; sleep 0.8
      M 190 580; xdotool click 1; sleep 0.8; SHOT popup-sorting
      M 190 619; sleep 0.5; SHOT popup-sorting-hover ;;
    error)
      seed 24 1 false; start_app $name
      rm -f "$D"/*.png; sleep 0.5
      M 732 420; xdotool click 1; sleep 0.9; M 5 500; sleep 0.3; SHOT error ;;
    *) echo "unknown state $name" >&2 ;;
  esac
  stop_app
done
exit 0
