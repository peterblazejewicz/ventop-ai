#!/bin/bash
# X26 value checks, one build at a time: 60 s --stream 1000 while a 1 Hz sampler reads hwmon fan1..5
# and the INA232 power/voltage/current (one shell, back-to-back reads P,V,I, then I,V,P on odd seconds).
# usage: check.sh <bin label>
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X26; b=$1
F=/sys/class/hwmon/hwmon0; I=/sys/class/hwmon/hwmon9
( for s in $(seq 1 60); do
    if [ $((s % 2)) -eq 0 ]; then p=$(cat $I/power1_input); v=$(cat $I/in1_input); c=$(cat $I/curr1_input); o=PVI;
    else c=$(cat $I/curr1_input); v=$(cat $I/in1_input); p=$(cat $I/power1_input); o=IVP; fi
    echo "$(date +%s.%N) $o P=$p V=$v I=$c fan=$(cat $F/fan1_input),$(cat $F/fan2_input),$(cat $F/fan3_input),$(cat $F/fan4_input),$(cat $F/fan5_input)"
    sleep 1
  done ) > $R/K_${b}_sampler.txt &
SP=$!
bin/ventop-ai-$b --stream 1000 --duration 60 > $R/K_${b}_stream.out 2>/dev/null
wait $SP
echo "$(date +%T) check $b done"
