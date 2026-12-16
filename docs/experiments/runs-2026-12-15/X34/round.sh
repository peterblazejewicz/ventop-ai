#!/bin/bash
# X34 round: pinned 60 s --stream 1000 with the profiling hook, base (x34base) and candidate
# (x34) interleaved. usage: round.sh <round>; odd rounds base first, even rounds candidate first.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X34; r=$1; mkdir -p $R
export EDGETOP_PROF_EVERY=1
if [ $((r % 2)) -eq 1 ]; then order="x34base x34"; else order="x34 x34base"; fi
for core in 2 5; do
  for b in $order; do
    echo "$(date +%T) r$r core$core $b start load=$(cut -d' ' -f1 /proc/loadavg)"
    taskset -c $core env EDGETOP_PROF=1 bin/ventop-ai-$b --stream 1000 --duration 60 >$R/C_r${r}_core${core}_$b.out 2>$R/C_r${r}_core${core}_$b.ndjson
    sleep 2
  done
done
echo "$(date +%T) r$r done"
pgrep -fa 'ventop-ai-' | grep -v pgrep || echo "clean"
