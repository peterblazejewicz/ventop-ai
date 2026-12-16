#!/bin/bash
# C1 round: pinned 60 s streams (plain and --proc gnome-shell), hook on, x02 and s1 interleaved.
# usage: c1round.sh <round>; odd rounds x02 first.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/C1; r=$1; mkdir -p $R
export EDGETOP_PROF_EVERY=1
if [ $((r % 2)) -eq 1 ]; then order="x02 s1"; else order="s1 x02"; fi
for core in 2 5; do
  for mode in plain proc; do
    if [ $mode = proc ]; then args="--proc gnome-shell"; else args=""; fi
    for b in $order; do
      if pgrep -f "bin/ventop-ai-" >/dev/null; then echo "other ventop-ai running, waiting"; sleep 20; fi
      echo "$(date +%T) r$r core$core $mode $b start lastpid=$(cut -d' ' -f5 /proc/loadavg)"
      taskset -c $core env EDGETOP_PROF=1 bin/ventop-ai-$b --stream 1000 --duration 60 $args >/dev/null 2>$R/C_r${r}_core${core}_${mode}_$b.ndjson
      sleep 2
    done
  done
done
echo "$(date +%T) r$r done"
