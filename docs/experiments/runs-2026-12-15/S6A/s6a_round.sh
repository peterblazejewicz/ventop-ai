#!/bin/bash
# S6A round: pinned 60 s --stream 1000 with the profiling hook, s4 / s5 / s6 three-way interleaved
# (Fable's S6 confirmation spec + C5b spinning-fan pinned check). usage: s6a_round.sh <round>;
# round 1 order s4 s5 s6, round 2 order s6 s5 s4. Fan RPM logged before and after each round.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/S6A; r=$1; mkdir -p $R
fan() { for f in /sys/class/hwmon/hwmon*/fan*_input; do printf '%s=%s ' ${f#/sys/class/hwmon/} $(cat $f); done; echo; }
export EDGETOP_PROF_EVERY=1
if [ $((r % 2)) -eq 1 ]; then order="s4 s5 s6"; else order="s6 s5 s4"; fi
echo "$(date +%T) r$r fan before $(fan)"
for core in 2 5; do
  for b in $order; do
    echo "$(date +%T) r$r core$core $b start load=$(cut -d' ' -f1 /proc/loadavg) fan1=$(cat /sys/class/hwmon/hwmon0/fan1_input)"
    taskset -c $core env EDGETOP_PROF=1 timeout 90 bin/ventop-ai-$b --stream 1000 --duration 60 >$R/C_r${r}_core${core}_$b.out 2>$R/C_r${r}_core${core}_$b.ndjson
    sleep 2
  done
done
echo "$(date +%T) r$r fan after $(fan)"
echo "$(date +%T) r$r done"
pgrep -fa 'ventop-ai-' | grep -v pgrep || echo "clean"
