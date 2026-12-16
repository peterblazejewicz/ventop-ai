#!/bin/bash
# C5b: ventuno-one spinning-fan path check of s5 (X26-a restructured refresh_fan_state), hook off.
# usage: c5b.sh parity | bench <pass> <label> | fan
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/C5b; mkdir -p $R; unset EDGETOP_PROF EDGETOP_PROF_EVERY
fan() { for f in /sys/class/hwmon/hwmon*/fan*_input; do printf '%s=%s ' ${f#/sys/class/hwmon/} $(cat $f); done; echo; }
step=$1; a=$2; b=$3
case $step in
parity)
  echo "$(date +%T) fan $(fan)"
  echo "$(date +%T) parity s4 vs s5"
  timeout 120 python3 tools/parity.py bin/ventop-ai-s4 bin/ventop-ai-s5 20 --proc gnome-shell > $R/P_parity_s4_s5.txt 2>&1
  sleep 2
  echo "$(date +%T) pair s4 + s5 raw"
  timeout 60 bin/ventop-ai-s4 --stream 1000 --duration 20 --proc gnome-shell > $R/P_pair_s4.ndjson 2>/dev/null &
  timeout 60 bin/ventop-ai-s5 --stream 1000 --duration 20 --proc gnome-shell > $R/P_pair_s5.ndjson 2>/dev/null &
  wait
  echo "$(date +%T) fan $(fan)" ;;
bench)
  echo "$(date +%T) fan $(fan)"
  echo "$(date +%T) bench --quick --only stream p$a $b"
  timeout 540 python3 tools/bench.py bin/ventop-ai-$b $b --quick --only stream > $R/G_stream_p${a}_${b}.jsonl 2>&1 ;;
esac
echo "$(date +%T) done $step $a $b"
pgrep -fa 'ventop-ai-' | grep -v -e pgrep -e c5b.sh || echo "clean"
