#!/bin/bash
# Per-zone age run with a private ftrace instance (pread64 + stdout write of the ventop-ai process).
# Args: stream|mcp build. Hook off, cpu2. Writes F_<mode>_<build>.trace and .fdmap
cd ~/develop/ventop-ai/exp-2026-12-15; R=runs/X28; m=$1; b=$2
T=/sys/kernel/tracing/instances/x28
sudo mkdir -p $T
echo mono | sudo tee $T/trace_clock >/dev/null
echo 16384 | sudo tee $T/buffer_size_kb >/dev/null
echo 'comm ~ "ventop-ai-*"' | sudo tee $T/events/syscalls/sys_enter_pread64/filter >/dev/null
echo 'fd == 1 && comm ~ "ventop-ai-*"' | sudo tee $T/events/syscalls/sys_enter_write/filter >/dev/null
echo 1 | sudo tee $T/events/syscalls/sys_enter_pread64/enable $T/events/syscalls/sys_enter_write/enable >/dev/null
echo | sudo tee $T/trace >/dev/null; echo 1 | sudo tee $T/tracing_on >/dev/null
echo "$(date +%T) ftrace $m $b"
if [ $m = stream ]; then
  timeout 75 taskset -c 2 bin/ventop-ai-$b --stream 1000 --duration 60 > /dev/null 2>&1 &
else
  timeout 120 python3 $R/x28mcp.py bin/ventop-ai-$b 2 diag $R/F_mcp_$b &
fi
sleep 20; pid=$(pgrep -x ventop-ai-$b | head -1)
ls -l /proc/$pid/fd > $R/F_${m}_$b.fdmap; echo "pid $pid" >> $R/F_${m}_$b.fdmap
wait
echo 0 | sudo tee $T/tracing_on >/dev/null
sudo cat $T/trace > $R/F_${m}_$b.trace
echo 0 | sudo tee $T/events/syscalls/sys_enter_pread64/enable $T/events/syscalls/sys_enter_write/enable >/dev/null
sudo rmdir $T
echo "$(date +%T) done $(wc -l < $R/F_${m}_$b.trace) lines"; pgrep -af "ventop-ai-(s1|x28)" || true
