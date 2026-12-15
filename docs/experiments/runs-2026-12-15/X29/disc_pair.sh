#!/bin/bash
# X29 discovery pair: base and candidate stream side by side (no --proc), launch_drv.py launches
# the clients. usage: disc_pair.sh npu|drm <tag> <first bin label> <second bin label> <spec>...
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X29; kind=$1; tag=$2; A=$3; B=$4; shift 4
n=$#; dur=$(( 8 + n * 26 ))
[ -e ~/develop/.board-lock ] && { echo "lock present"; cat ~/develop/.board-lock; exit 3; }
pgrep -x llama-server >/dev/null && { echo "NPU busy"; exit 3; }
printf 'who: claude-code (X29 worker)\ntask: X29 %s discovery pair, %s s\nuntil: %s\n' "$kind" "$dur" \
  "$(date -d "+$((dur / 60 + 2)) min" '+%Y-%m-%d %H:%M %Z')" > ~/develop/.board-lock
bin/ventop-ai-$A --stream 1000 --duration $dur > $R/D_${kind}_${tag}_$A.ndjson 2>/dev/null &
PA=$!
sleep 0.5
bin/ventop-ai-$B --stream 1000 --duration $dur > $R/D_${kind}_${tag}_$B.ndjson 2>/dev/null &
PB=$!
sleep 3
python3 $R/launch_drv.py $kind $R/D_${kind}_${tag}_launches.jsonl "$@"
wait $PA $PB
rm -f ~/develop/.board-lock
pgrep -fa 'llama-server|drm_client|ventop-ai-' | grep -v pgrep || echo "clean: no client or ventop left"
