#!/usr/bin/env bash
# Headless GUI harness: a private session bus + a virtual kwin_wayland (1380x920).
# Never touches the real display.
#
#   scripts/headless/run.sh <name> [--x11] [--plasma] <script.sh>
#
# The script runs with WAYLAND_DISPLAY=ws-<name> (and DISPLAY=:<n> with --x11), WS_OUT (output
# dir, default /tmp/ws-headless/<name>) and WS_SHOT (path of shot.py) exported.
# Env: HEADLESS_TIMEOUT (seconds, default 600; the whole session is killed, exit 124).
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [ "${1:-}" = "--inner" ]; then
  shift
  name=$1; x11=$2; plasma=$3; script=$4
  export WS_OUT WS_SHOT="$HERE/shot.py"
  sock="ws-$name"
  kwin_wayland --virtual --no-lockscreen --socket="$sock" --width 1380 --height 920 \
    >"$WS_OUT/kwin.log" 2>&1 &
  kwin_pid=$!
  xw_pid=""; plasma_pid=""
  cleanup() {
    # Everything the script started (daemon, window, ...) lives in this session.
    me_sid=$(ps -o sid= -p $$ | tr -d ' ')
    for p in $(pgrep -s "$me_sid"); do
      case $p in $$|$PPID|$kwin_pid|$xw_pid|$plasma_pid) ;; *) kill -TERM "$p" 2>/dev/null ;; esac
    done
    for p in $xw_pid $plasma_pid $kwin_pid; do
      [ -n "$p" ] && kill -TERM "$p" 2>/dev/null
    done
    sleep 2
    for p in $xw_pid $plasma_pid $kwin_pid; do
      [ -n "$p" ] && kill -KILL "$p" 2>/dev/null
    done
  }
  trap cleanup EXIT
  for _ in $(seq 100); do
    [ -S "$XDG_RUNTIME_DIR/$sock" ] && break
    sleep 0.1
  done
  if [ ! -S "$XDG_RUNTIME_DIR/$sock" ]; then
    echo "kwin socket $sock did not appear" >&2
    exit 1
  fi
  export WAYLAND_DISPLAY="$sock"
  if [ "$plasma" = 1 ]; then
    /usr/bin/python3 -I "$HERE/fake-plasma.py" >"$WS_OUT/fake-plasma.log" 2>&1 &
    plasma_pid=$!
    for _ in $(seq 100); do
      if [ -e "$WS_OUT/fake-plasma.ready" ]; then break; fi
      sleep 0.1
    done
    [ -e "$WS_OUT/fake-plasma.ready" ] || { echo "fake-plasma did not start" >&2; exit 1; }
  fi
  if [ "$x11" = 1 ]; then
    n=90
    while [ -e "/tmp/.X11-unix/X$n" ] || [ -e "/tmp/.X$n-lock" ]; do n=$((n + 1)); done
    Xwayland ":$n" -fullscreen -geometry 1380x920 >"$WS_OUT/xwayland.log" 2>&1 &
    xw_pid=$!
    for _ in $(seq 100); do
      [ -S "/tmp/.X11-unix/X$n" ] && break
      sleep 0.1
    done
    if [ ! -S "/tmp/.X11-unix/X$n" ]; then
      echo "Xwayland socket :$n did not appear" >&2
      exit 1
    fi
    export DISPLAY=":$n"
    sleep 1
  else
    unset DISPLAY
  fi
  bash "$script" >"$WS_OUT/script.log" 2>&1
  exit $?
fi

name=${1:?usage: run.sh <name> [--x11] [--plasma] <script.sh>}
shift
x11=0; plasma=0
while [ $# -gt 1 ]; do
  case "$1" in
    --x11) x11=1 ;;
    --plasma) plasma=1 ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
  shift
done
script=$(realpath "${1:?script missing}")
export WS_OUT="${WS_OUT:-/tmp/ws-headless/$name}"
mkdir -p "$WS_OUT"
rm -f "$WS_OUT/fake-plasma.ready"
export WS_OUT
# A private runtime dir: instance locks, sockets and kwin's wayland socket stay out of the
# owner's real $XDG_RUNTIME_DIR. Removed after the session is reaped.
XDG_RUNTIME_DIR=$(mktemp -d -t ws-rt.XXXXXX)
export XDG_RUNTIME_DIR
# The session runs in its own session (setsid) so it can be reaped as a whole: on timeout, on
# INT/TERM and on normal exit everything still in that session is killed.
TO="${HEADLESS_TIMEOUT:-600}"
setsid dbus-run-session -- "$HERE/run.sh" --inner "$name" "$x11" "$plasma" "$script" \
  >"$WS_OUT/session.log" 2>&1 &
SID=$!
reap() {
  pkill -TERM -s "$SID" 2>/dev/null
  sleep 2
  pkill -KILL -s "$SID" 2>/dev/null
}
trap 'reap; rm -rf "$XDG_RUNTIME_DIR"; exit 130' INT TERM
SECONDS=0
rc=0
while kill -0 "$SID" 2>/dev/null; do
  if [ "$SECONDS" -ge "$TO" ]; then
    echo "run.sh $name: timeout after ${TO}s, killing the session" >&2
    rc=124
    break
  fi
  sleep 0.2
done
if [ "$rc" = 0 ]; then wait "$SID"; rc=$?; fi
reap
rm -rf "$XDG_RUNTIME_DIR"
echo "run.sh $name: exit $rc (logs in $WS_OUT)"
exit $rc
