#!/bin/bash
# X06 guard round: bench.py --quick --only stream and pinned MCP (cpu2, 30 rounds), hook off.
# usage: guard.sh <round>; odd rounds base first.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X06; r=$1
if [ $((r % 2)) -eq 1 ]; then order="x06base x06"; else order="x06 x06base"; fi
for b in $order; do
  echo "$(date +%T) guard r$r stream $b"
  env -u EDGETOP_PROF python3 tools/bench.py bin/ventop-ai-$b $b --quick --only stream > $R/G_stream_${b}_r$r.jsonl 2>&1
done
for b in $order; do
  echo "$(date +%T) guard r$r mcp $b"
  env -u EDGETOP_PROF taskset -c 2 python3 tools/bench.py bin/ventop-ai-$b $b --only mcp > $R/G_mcp30_core2_${b}_r$r.jsonl 2>&1
done
echo "$(date +%T) guard r$r done"
