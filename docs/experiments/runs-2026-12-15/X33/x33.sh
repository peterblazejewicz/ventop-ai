#!/bin/bash
# X33: temporary GENI I2C runtime-PM autosuspend delay on a90000.i2c (INA232 bus), ventuno-one only.
# The original delay is stored once in runs/X33/orig_delay.txt and ALWAYS written back on exit.
# usage: x33.sh mcp <round> off|on | power <round> | check
# odd rounds: original delay first; even rounds: 1500 first.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X33; mkdir -p $R; unset EDGETOP_PROF EDGETOP_PROF_EVERY
P=/sys/devices/platform/soc@0/ac0000.geniqup/a90000.i2c/power
[ -f $R/orig_delay.txt ] || cat $P/autosuspend_delay_ms > $R/orig_delay.txt
ORIG=$(cat $R/orig_delay.txt)
restore() {
  echo "$ORIG" | sudo -n tee $P/autosuspend_delay_ms >/dev/null
  echo "$(date +%T) restored autosuspend_delay_ms=$(cat $P/autosuspend_delay_ms) (orig $ORIG) runtime_status=$(cat $P/runtime_status)" | tee -a $R/sysfs.log
  pkill -f 'bin/ventop-ai-s4' 2>/dev/null
}
trap restore EXIT
trap 'exit 130' INT TERM HUP
setd() {
  echo "$1" | sudo -n tee $P/autosuspend_delay_ms >/dev/null
  echo "$(date +%T) set autosuspend_delay_ms=$(cat $P/autosuspend_delay_ms) runtime_status=$(cat $P/runtime_status)" | tee -a $R/sysfs.log
  sleep 2
}
pm() { echo "active_ms=$(cat $P/runtime_active_time) suspended_ms=$(cat $P/runtime_suspended_time) status=$(cat $P/runtime_status)"; }
step=$1; r=$2; hook=$3
if [ $((r % 2)) -eq 1 ]; then order="$ORIG 1500"; else order="1500 $ORIG"; fi
case $step in
mcp)
  for core in 2 5; do
    for d in $order; do
      setd $d
      f=$R/M_${hook}_core${core}_d${d}_r$r
      echo "$(date +%T) mcp hook=$hook r$r core$core delay=$d pm_before $(pm)" | tee -a $R/sysfs.log
      if [ "$hook" = on ]; then
        rm -f $f.prof.ndjson
        timeout 120 env EDGETOP_PROF=$PWD/$f.prof.ndjson EDGETOP_PROF_EVERY=1 taskset -c $core python3 tools/bench.py bin/ventop-ai-s4 s4 --only mcp > $f.jsonl 2>&1
      else
        timeout 120 taskset -c $core python3 tools/bench.py bin/ventop-ai-s4 s4 --only mcp > $f.jsonl 2>&1
      fi
      echo "$(date +%T) mcp done pm_after $(pm)" | tee -a $R/sysfs.log
    done
  done ;;
power)
  for d in $order; do
    setd $d
    f=$R/W_d${d}_r$r
    echo "$(date +%T) power r$r delay=$d pm_before $(pm)" | tee -a $R/sysfs.log
    timeout 90 taskset -c 2 bin/ventop-ai-s4 --stream 1000 --duration 60 > $f.ndjson 2>/dev/null
    echo "$(date +%T) power done pm_after $(pm)" | tee -a $R/sysfs.log
    sleep 2
  done ;;
check)
  echo "$(date +%T) check autosuspend_delay_ms=$(cat $P/autosuspend_delay_ms) orig=$ORIG $(pm)" | tee -a $R/sysfs.log ;;
esac
echo "$(date +%T) done $step $r $hook"
pgrep -fa 'ventop-ai-' | grep -v -e pgrep -e x33.sh || echo "clean"
