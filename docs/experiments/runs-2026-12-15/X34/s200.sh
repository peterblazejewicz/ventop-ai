#!/bin/bash
# X34: 60 s --stream 200 pinned cpu2, hook on, once per build (base first).
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X34; mkdir -p $R
export EDGETOP_PROF_EVERY=1
for b in x34base x34; do
  echo "$(date +%T) s200 $b start"
  taskset -c 2 env EDGETOP_PROF=1 bin/ventop-ai-$b --stream 200 --duration 60 >$R/S200_core2_$b.out 2>$R/S200_core2_$b.ndjson
  sleep 2
done
echo "$(date +%T) s200 done"
pgrep -fa 'ventop-ai-' | grep -v pgrep || echo "clean"
