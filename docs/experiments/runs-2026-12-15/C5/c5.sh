#!/bin/bash
# C5 confirmation of s5 (s4 + X26-a + 1 mW power rounding), ventuno-two half, hook off.
# usage: c5.sh bench <pass> <label> | mcp <round> | parity | mcpcmp | events <i> | npu | diag | tui <round>
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/C5; mkdir -p $R; unset EDGETOP_PROF EDGETOP_PROF_EVERY
step=$1; a=$2; b=$3
case $step in
bench)
  echo "$(date +%T) bench --quick p$a $b"
  timeout 540 python3 tools/bench.py bin/ventop-ai-$b $b --quick > $R/B_p${a}_${b}.jsonl 2>&1 ;;
mcp)
  if [ $((a % 2)) -eq 1 ]; then order="s4 s5"; else order="s5 s4"; fi
  for core in 2 5; do
    for x in $order; do
      echo "$(date +%T) mcp r$a core$core $x"
      timeout 120 taskset -c $core python3 tools/bench.py bin/ventop-ai-$x $x --only mcp > $R/M_mcp30_core${core}_${x}_r$a.jsonl 2>&1
    done
  done ;;
parity)
  echo "$(date +%T) parity 051 vs s5"
  timeout 120 python3 tools/parity.py bin/ventop-ai-051 bin/ventop-ai-s5 20 --proc gnome-shell > $R/P_parity_051_s5.txt 2>&1
  sleep 2
  echo "$(date +%T) parity s4 vs s5"
  timeout 120 python3 tools/parity.py bin/ventop-ai-s4 bin/ventop-ai-s5 20 --proc gnome-shell > $R/P_parity_s4_s5.txt 2>&1
  sleep 2
  echo "$(date +%T) pair s4 + s5 raw"
  timeout 60 bin/ventop-ai-s4 --stream 1000 --duration 20 --proc gnome-shell > $R/P_pair_s4.ndjson 2>/dev/null &
  timeout 60 bin/ventop-ai-s5 --stream 1000 --duration 20 --proc gnome-shell > $R/P_pair_s5.ndjson 2>/dev/null &
  wait ;;
mcpcmp)
  echo "$(date +%T) mcp_compare 051 vs s5"
  timeout 240 python3 tools/mcp_compare.py bin/ventop-ai-051 bin/ventop-ai-s5 5 > $R/P_mcp_compare_051_s5.txt 2>&1 ;;
events)
  echo "$(date +%T) events s5 $a"
  timeout 300 bash tools/proc_events_check_shift.sh bin/ventop-ai-s5 > $R/E_events_s5_$a.txt 2>&1 ;;
npu)
  st() { date; uptime; free -m; grep -E '^(MemTotal|MemFree|MemAvailable|Cached|AnonPages|Shmem|SUnreclaim):' /proc/meminfo
         echo "--- dmesg fastrpc"; sudo -n dmesg | grep -i fastrpc | tail -40
         echo "--- remoteproc"; for r in /sys/class/remoteproc/remoteproc*; do echo "$r $(cat $r/name) $(cat $r/state)"; done; }
  st > $R/pre_state.txt 2>&1
  echo "$(date +%T) npu probe s5"
  timeout 300 bash tools/npu_probe_check.sh bin/ventop-ai-s5 $R/n1 > $R/n1_probe.txt 2>&1
  cat $R/n1_probe.txt
  st > $R/post_state.txt 2>&1 ;;
tui)
  # TUI recheck after the 5.19 % s5 p2 value: bench.py --quick --only tui, odd rounds s4 first
  if [ $((a % 2)) -eq 1 ]; then order="s4 s5"; else order="s5 s4"; fi
  for x in $order; do
    echo "$(date +%T) tui r$a $x"
    timeout 120 python3 tools/bench.py bin/ventop-ai-$x $x --quick --only tui > $R/T_tui_${x}_r$a.jsonl 2>&1
  done ;;
diag)
  for x in s4 s5; do
    echo "$(date +%T) diag $x"
    ( printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"c5","version":"0"}}}'
      sleep 1
      printf '%s\n' '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_ai_diagnostics","arguments":{}}}'
      sleep 2 ) | timeout 20 bin/ventop-ai-$x --mcp 2>/dev/null | tail -1 > $R/P_diag_$x.json
    sleep 1
  done ;;
esac
echo "$(date +%T) done $step $a $b"
pgrep -fa 'ventop-ai-|llama-server' | grep -v -e pgrep -e c5.sh || echo "clean"
