#!/bin/bash
# X34 guard, hook off: bench.py --quick --only stream (round RN, order ORDER) and pinned MCP cpu2 (30 calls); round 1 was guard.sh (base first).
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X34; RN=${1:-2}; ORDER=${2:-"x34 x34base"}; unset EDGETOP_PROF EDGETOP_PROF_EVERY
for b in $ORDER; do
  echo "$(date +%T) bench stream $b"
  python3 tools/bench.py bin/ventop-ai-$b $b --quick --only stream > $R/G_stream_${b}_r$RN.jsonl 2>&1
done
for b in $ORDER; do
  echo "$(date +%T) mcp cpu2 $b"
  taskset -c 2 python3 tools/bench.py bin/ventop-ai-$b $b --only mcp > $R/M_mcp30_core2_${b}_r$RN.jsonl 2>&1
done
echo "$(date +%T) guard done"
pgrep -fa 'ventop-ai-' | grep -v pgrep || echo "clean"
