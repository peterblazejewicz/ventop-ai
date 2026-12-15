#!/bin/bash
# X26 round: pinned 60 s --stream 1000 with the profiling hook; x26base, x26b1, x26b2 interleaved,
# order rotated per round. stdout kept (fan/power values). usage: round.sh <round number>
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X26; r=$1
export EDGETOP_PROF_EVERY=1
case $((r % 3)) in 1) order="x26base x26b1 x26b2";; 2) order="x26b1 x26b2 x26base";; 0) order="x26b2 x26base x26b1";; esac
for core in 2 5; do
  for b in $order; do
    echo "$(date +%T) r$r core$core $b start fan1=$(cat /sys/class/hwmon/hwmon0/fan1_input) cpuss=$(cat $(grep -l cpuss-0-0 /sys/class/thermal/thermal_zone*/type | head -1 | xargs dirname)/temp)"
    taskset -c $core env EDGETOP_PROF=1 bin/ventop-ai-$b --stream 1000 --duration 60 >$R/C_r${r}_core${core}_$b.out 2>$R/C_r${r}_core${core}_$b.ndjson
    sleep 2
  done
done
echo "$(date +%T) r$r done"
