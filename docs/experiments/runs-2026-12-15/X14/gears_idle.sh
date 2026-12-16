#!/bin/bash
# X14 idle-then-active GPU client: start glxgears on the Xwayland display, stop it (SIGSTOP) after
# 2 s (vsync off, 1280x720: about 47 % GPU busy when running; with vsync it is about 0.01 %), then <n> cycles of: idle 15 s + random 0-1 s, SIGCONT (logged, epoch ms), run 8 s, SIGSTOP.
# Kills only the glxgears it started. usage: gears_idle.sh <n>
XW=$(pgrep -x Xwayland | head -1)
eval "$(tr '\0' '\n' < /proc/$XW/environ | grep -E '^(DISPLAY|XAUTHORITY)=' | sed 's/^/export /')"
vblank_mode=0 glxgears -geometry 1280x720 >/dev/null 2>&1 &
G=$!
trap 'kill -CONT $G 2>/dev/null; kill -TERM $G 2>/dev/null; wait $G 2>/dev/null' EXIT
ms() { date +%s%3N; }
sleep 2
kill -STOP $G; echo "{\"ev\": \"start\", \"pid\": $G, \"ms\": $(ms)}"
for i in $(seq 1 $1); do
  sleep $(python3 -c 'import random; print(15 + random.random())')
  kill -CONT $G; echo "{\"ev\": \"cont\", \"i\": $i, \"ms\": $(ms)}"
  sleep 8
  kill -STOP $G; echo "{\"ev\": \"stop\", \"i\": $i, \"ms\": $(ms)}"
done
sleep 3
