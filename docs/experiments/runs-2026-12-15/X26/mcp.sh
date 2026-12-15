#!/bin/bash
# X26 B2 pinned MCP: bench.py --only mcp (30 rounds), x26base and x26b2 interleaved on cpu2 and cpu5,
# hook off. usage: mcp.sh <round>; odd rounds base first.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X26; r=$1
if [ $((r % 2)) -eq 1 ]; then order="x26base x26b2"; else order="x26b2 x26base"; fi
for core in 2 5; do
  for b in $order; do
    echo "$(date +%T) mcp r$r core$core $b"
    env -u EDGETOP_PROF taskset -c $core python3 tools/bench.py bin/ventop-ai-$b $b --only mcp > $R/M_mcp30_core${core}_${b}_r$r.jsonl 2>&1
  done
done
echo "$(date +%T) mcp r$r done"
