# Sourced by sidebar.sh (X11 only; WS_STEPS=scripts/headless/gallery-steps.sh): gallery states.
# Coordinates for the 1380x920 window; WS_DX shifts x (Rust under Xwayland draws ~2 px right).
DX=${WS_DX:-0}
M() { xdotool mousemove $(($1 + DX)) "$2"; }
xdotool mousemove 5 500; sleep 0.3
M 732 420; sleep 0.8; SHOT card-hover
M 1206 242; sleep 0.4; xdotool click 1; sleep 0.3
xdotool type --delay 80 "wall1"; sleep 0.8; SHOT search-matches
M 1000 600; sleep 0.4; SHOT search-matches-nofocus-hover
xdotool key BackSpace BackSpace BackSpace BackSpace BackSpace; xdotool type --delay 80 "zzz"; sleep 0.8; SHOT search-none
M 1206 242; sleep 0.4; SHOT search-none-hover
M 1311 243; xdotool click 1; sleep 0.8; SHOT search-cleared
xdotool key Tab; sleep 0.4; SHOT tab-1
xdotool key Tab; sleep 0.4; SHOT tab-2
M 700 600; xdotool click --repeat 4 --delay 100 5; sleep 0.8; SHOT scrolled
# Tab from the page (nothing clicked yet in a fresh session is not possible here; the first
# Tab after the search clear lands on the first card).
