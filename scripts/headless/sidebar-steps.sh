# Sourced by sidebar.sh (X11 only): xdotool states of the sidebar. Coordinates for the 1380x920
# window; WS_DX shifts x (Rust under Xwayland draws ~2 px right).
DX=${WS_DX:-0}
M() { xdotool mousemove $(($1 + DX)) "$2"; }
xdotool mousemove 5 500; sleep 0.3
M 300 737; sleep 0.6; SHOT num-hover
M 100 737; xdotool click 1; sleep 0.6; SHOT num-focus
M 190 839; xdotool click 1; sleep 0.8; SHOT select-open
M 190 878; sleep 0.5; SHOT select-hover
xdotool key Escape; sleep 0.5; SHOT select-closed
M 54 699; xdotool mousedown 1; sleep 0.2; M 120 699; sleep 0.2; M 200 699; sleep 0.5; SHOT slider-drag
xdotool mouseup 1; sleep 0.8; SHOT slider-released
M 100 737; xdotool click --repeat 3 --delay 80 1; sleep 0.3; xdotool type --delay 80 "4"; sleep 0.5; SHOT num-typed
xdotool key Return; sleep 0.8
M 318 613; xdotool click 1; sleep 1.2; SHOT rotate-on
