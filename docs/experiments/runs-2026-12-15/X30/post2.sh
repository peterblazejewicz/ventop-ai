#!/bin/bash
# X30 guard (hook off): bench.py --quick --only stream, 2 rounds, then pinned MCP cpu2, 2 rounds; order alternated.
cd ~/develop/ventop-ai/exp-2026-12-15
for r in 1 2; do
  if [ $r = 2 ]; then order="cand base"; else order="base cand"; fi
  for b in $order; do echo "== stream r$r $b $(date +%T) load $(cut -d' ' -f1 /proc/loadavg)"; python3 tools/bench.py bin/ventop-ai-x30$b x30$b --quick --only stream > runs/X30/G_stream_r${r}_$b.jsonl 2>&1; done
done
for r in 1 2; do
  if [ $r = 2 ]; then order="cand base"; else order="base cand"; fi
  for b in $order; do echo "== mcp r$r $b $(date +%T)"; taskset -c 2 python3 tools/bench.py bin/ventop-ai-x30$b x30$b --only mcp > runs/X30/G_mcp_c2_r${r}_$b.jsonl 2>&1; done
done
echo DONE $(date +%T)
