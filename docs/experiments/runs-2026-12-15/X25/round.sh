#!/bin/bash
# X25 round: pinned 60 s --stream 1000 with the profiling hook, base (x06) and candidate (x25)
# interleaved. usage: round.sh <round>; odd rounds base first, even rounds candidate first.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X25; r=$1
export EDGETOP_PROF_EVERY=1
if [ $((r % 2)) -eq 1 ]; then order="x06 x25"; else order="x25 x06"; fi
for core in 2 5; do
  for b in $order; do
    echo "$(date +%T) r$r core$core $b start lastpid=$(cut -d' ' -f5 /proc/loadavg)"
    taskset -c $core env EDGETOP_PROF=1 bin/ventop-ai-$b --stream 1000 --duration 60 >/dev/null 2>$R/C_r${r}_core${core}_$b.ndjson
    sleep 2
  done
done
echo "$(date +%T) r$r done"
