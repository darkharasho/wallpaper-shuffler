# Sourced by sidebar.sh: scroll the page to the bottom and shoot the library panel.
xdotool mousemove 700 500; sleep 0.3
for _ in $(seq 40); do xdotool click 5; done; sleep 1; SHOT scrolled
