#!/bin/bash
# X31 round: pinned 60 s --stream 1000, hook on, s1 and x31 interleaved, cpu2 then cpu5.
# usage: x31round.sh <round>; odd rounds s1 first.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X31; r=$1; mkdir -p $R
export EDGETOP_PROF_EVERY=1
if [ $((r % 2)) -eq 1 ]; then order="s1 x31"; else order="x31 s1"; fi
for core in 2 5; do
  for b in $order; do
    if pgrep -f "bin/ventop-ai-" >/dev/null; then echo "other ventop-ai running, waiting"; sleep 20; fi
    echo "$(date +%T) r$r core$core $b start lastpid=$(cut -d' ' -f5 /proc/loadavg)"
    taskset -c $core env EDGETOP_PROF=1 bin/ventop-ai-$b --stream 1000 --duration 60 >/dev/null 2>$R/C_r${r}_core${core}_$b.ndjson
    sleep 2
  done
done
echo "$(date +%T) r$r done"
