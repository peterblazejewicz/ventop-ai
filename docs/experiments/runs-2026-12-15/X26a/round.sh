#!/bin/bash
# X26a round: pinned 60 s --stream 1000 with the profiling hook, base (x26abase = s3 + B2) and
# candidate (x26a) interleaved; odd rounds base first. stdout kept (fan values). A 2 Hz sampler
# pinned to cpu7 logs the fan cooling-device state and cpuss-0-0 (no fan I2C reads).
# usage: round.sh <round number>
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X26a; r=$1
export EDGETOP_PROF_EVERY=1
if [ $((r % 2)) -eq 1 ]; then order="x26abase x26a"; else order="x26a x26abase"; fi
CD=$(grep -l emc2305_fan /sys/class/thermal/cooling_device*/type | head -1 | xargs dirname)
TZ0=$(grep -lx cpuss-0-0-thermal /sys/class/thermal/thermal_zone*/type | head -1 | xargs dirname)
for core in 2 5; do
  for b in $order; do
    echo "$(date +%T) r$r core$core $b start fan_state=$(cat $CD/cur_state) cpuss=$(cat $TZ0/temp)"
    taskset -c 7 python3 $R/sampler.py $CD $TZ0 64 > $R/C_r${r}_core${core}_$b.cool.txt &
    SP=$!
    taskset -c $core env EDGETOP_PROF=1 bin/ventop-ai-$b --stream 1000 --duration 60 >$R/C_r${r}_core${core}_$b.out 2>$R/C_r${r}_core${core}_$b.ndjson
    wait $SP
  done
done
echo "$(date +%T) r$r done"
