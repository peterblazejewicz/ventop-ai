#!/bin/bash
# S6B guard (hook off): s6 (s5 + X34t + R1 core) vs s5, ventuno-two.
# usage: s6b.sh stream <pass> | mcp <round> | parity
# Odd pass/round: s5 first; even: s6 first (stream order s5, s6, s6, s5).
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/S6B; mkdir -p $R; unset EDGETOP_PROF EDGETOP_PROF_EVERY
step=$1; a=$2
if [ $((a % 2)) -eq 1 ]; then order="s5 s6"; else order="s6 s5"; fi
case $step in
stream)
  for x in $order; do
    echo "$(date +%T) stream p$a $x"
    timeout 280 python3 tools/bench.py bin/ventop-ai-$x $x --quick --only stream > $R/S_stream_${x}_p$a.jsonl 2>&1
  done ;;
mcp)
  for c in 2 5; do
    for x in $order; do
      echo "$(date +%T) mcp r$a core$c $x"
      timeout 120 taskset -c $c python3 tools/bench.py bin/ventop-ai-$x $x --only mcp > $R/M_mcp30_core${c}_${x}_r$a.jsonl 2>&1
    done
  done ;;
parity)
  echo "$(date +%T) parity s5 vs s6"
  timeout 120 python3 tools/parity.py bin/ventop-ai-s5 bin/ventop-ai-s6 20 --proc gnome-shell > $R/P_parity_s5_s6.txt 2>&1 ;;
esac
echo "$(date +%T) done $step $a"
pgrep -fa 'ventop-ai-|llama-server' | grep -v -e pgrep -e s6b.sh || echo "clean"
