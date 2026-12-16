#!/bin/bash
# C2 pinned MCP, one round per call: $1 = round, $2 = order ("s1 s2" or "s2 s1")
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/C2; unset EDGETOP_PROF EDGETOP_PROF_EVERY
for core in 2 5; do
  for b in $2; do
    echo "$(date +%T) mcp r$1 core$core $b"
    taskset -c $core python3 tools/bench.py bin/ventop-ai-$b $b --only mcp > $R/M_mcp30_core${core}_${b}_r$1.jsonl 2>&1
  done
done
