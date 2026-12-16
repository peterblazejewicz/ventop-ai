#!/bin/bash
# R1 board check of s5lim (s5 + edgetop-core rel/core-limit: file_cache limits, 0.3.1) vs s5, ventuno-two, hook off.
# usage: r1.sh stream <pass> | tui <round> | mcp <round> | parity
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/R1; mkdir -p $R; unset EDGETOP_PROF EDGETOP_PROF_EVERY
step=$1; a=$2
if [ $((a % 2)) -eq 1 ]; then order="s5 s5lim"; else order="s5lim s5"; fi
case $step in
stream)
  for x in $order; do
    echo "$(date +%T) stream p$a $x"
    timeout 280 python3 tools/bench.py bin/ventop-ai-$x $x --quick --only stream > $R/S_stream_${x}_p$a.jsonl 2>&1
  done ;;
tui)
  for x in $order; do
    echo "$(date +%T) tui r$a $x"
    timeout 120 python3 tools/bench.py bin/ventop-ai-$x $x --quick --only tui > $R/T_tui_${x}_r$a.jsonl 2>&1
  done ;;
mcp)
  for x in $order; do
    echo "$(date +%T) mcp r$a core2 $x"
    timeout 120 taskset -c 2 python3 tools/bench.py bin/ventop-ai-$x $x --only mcp > $R/M_mcp30_core2_${x}_r$a.jsonl 2>&1
  done ;;
parity)
  echo "$(date +%T) parity s5 vs s5lim"
  timeout 120 python3 tools/parity.py bin/ventop-ai-s5 bin/ventop-ai-s5lim 20 --proc gnome-shell > $R/P_parity_s5_s5lim.txt 2>&1 ;;
esac
echo "$(date +%T) done $step $a"
pgrep -fa 'ventop-ai-|llama-server' | grep -v -e pgrep -e r1.sh || echo "clean"
