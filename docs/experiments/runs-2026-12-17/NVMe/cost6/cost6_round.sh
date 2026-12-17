#!/bin/bash
# Slice 6 repeat (2026-12-17): candidate ventop-ai-nvme6, output runs/cost6; otherwise the same as tools/cost_round.sh.
# NVMe cost check 2026-12-17 (adapted from S6A s6a_round.sh): pinned 60 s --stream 1000 with the
# profiling hook (EDGETOP_PROF=1 EDGETOP_PROF_EVERY=1), base s6 (0.6.0) vs candidate nvme, taskset -c 2
# and -c 5. usage: cost6_round.sh <round>; round 1 order s6 nvme, round 2 order nvme s6. Fan RPM logged.
E=~/develop/ventop-ai/exp-2026-12-17; cd $E
R=runs/cost6; r=$1; mkdir -p $R
p=$(pgrep -af 'ventop|llama|fio ' | grep -v -e pgrep -e cost6_round); [ -z "$p" ] || { echo "STOP: $p"; exit 3; }
declare -A BIN=([s6]=$HOME/develop/ventop-ai/exp-2026-12-15/bin/ventop-ai-s6 [nvme6]=$E/bin/ventop-ai-nvme6)
fan() { for f in /sys/class/hwmon/hwmon*/fan*_input; do printf '%s=%s ' ${f#/sys/class/hwmon/} $(cat $f); done; echo; }
export EDGETOP_PROF_EVERY=1
if [ $((r % 2)) -eq 1 ]; then order="s6 nvme6"; else order="nvme6 s6"; fi
echo "$(date +%T) r$r fan before $(fan)"
for core in 2 5; do
  for b in $order; do
    echo "$(date +%T) r$r core$core $b start load=$(cut -d' ' -f1 /proc/loadavg) fan1=$(cat /sys/class/hwmon/hwmon0/fan1_input)"
    taskset -c $core env EDGETOP_PROF=1 timeout 90 ${BIN[$b]} --stream 1000 --duration 60 >$R/C_r${r}_core${core}_$b.out 2>$R/C_r${r}_core${core}_$b.ndjson
    sleep 2
  done
done
echo "$(date +%T) r$r fan after $(fan)"
echo "$(date +%T) r$r done"
pgrep -fa 'ventop-ai-' | grep -v pgrep || echo "clean"
