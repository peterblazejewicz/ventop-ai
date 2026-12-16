#!/bin/bash
# X14 lag test: both builds stream side by side (1000 ms, no --proc); vram_idle.py (3 allocations
# after 15 s idle each), then gears_idle.sh (3 SIGCONTs of a stopped glxgears after 15 s idle).
# usage: lag.sh <tag> <first bin label> <second bin label>
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X14; tag=$1; A=$2; B=$3; dur=150
[ -e ~/develop/.board-lock ] && { echo "lock present"; cat ~/develop/.board-lock; exit 3; }
printf 'who: claude-code (X14 worker)\ntask: X14 lag test %s, %s s\nuntil: %s\n' "$tag" "$dur" \
  "$(date -d "+$((dur / 60 + 2)) min" '+%Y-%m-%d %H:%M %Z')" > ~/develop/.board-lock
bin/ventop-ai-$A --stream 1000 --duration $dur > $R/L_${tag}_$A.ndjson 2>/dev/null &
PA=$!
sleep 0.5
bin/ventop-ai-$B --stream 1000 --duration $dur > $R/L_${tag}_$B.ndjson 2>/dev/null &
PB=$!
sleep 4
python3 $R/vram_idle.py 3 > $R/L_${tag}_events.jsonl
sleep 2
bash $R/gears_idle.sh 3 >> $R/L_${tag}_events.jsonl
wait $PA $PB
rm -f ~/develop/.board-lock
pgrep -fa 'glxgears|vram_idle|ventop-ai-' | grep -v pgrep || echo "clean: nothing left"
