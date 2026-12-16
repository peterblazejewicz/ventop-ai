#!/bin/bash
# X14 guard, hook off: bench.py --quick --only stream and pinned MCP cpu2 (30 rounds), s2 vs x14.
# usage: guard.sh <round>; odd rounds s2 first.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X14; r=$1; unset EDGETOP_PROF EDGETOP_PROF_EVERY
if [ $((r % 2)) -eq 1 ]; then order="s2 x14"; else order="x14 s2"; fi
for b in $order; do
  echo "$(date +%T) bench stream r$r $b"
  python3 tools/bench.py bin/ventop-ai-$b $b --quick --only stream > $R/G_stream_${b}_r$r.jsonl 2>&1
done
for b in $order; do
  echo "$(date +%T) mcp cpu2 r$r $b"
  taskset -c 2 python3 tools/bench.py bin/ventop-ai-$b $b --only mcp > $R/M_mcp30_core2_${b}_r$r.jsonl 2>&1
done
echo "$(date +%T) guard r$r done"
pgrep -fa 'ventop-ai-' | grep -v pgrep || echo "clean"
