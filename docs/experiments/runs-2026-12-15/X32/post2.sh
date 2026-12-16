#!/bin/bash
# X32 guard (hook off): bench.py --quick --only stream s1 vs x32, 2 rounds, then pinned MCP cpu2, 2 rounds; order alternated.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X32
for r in 1 2; do
  if [ $r = 2 ]; then order="cand base"; else order="base cand"; fi
  for b in $order; do
    bin=bin/ventop-ai-s1; [ $b = cand ] && bin=bin/ventop-ai-x32
    echo "== stream r$r $b $(date +%T) load $(cut -d' ' -f1 /proc/loadavg)"; python3 tools/bench.py $bin x32$b --quick --only stream > $R/G_stream_r${r}_$b.jsonl 2>&1
  done
done
for r in 1 2; do
  if [ $r = 2 ]; then order="cand base"; else order="base cand"; fi
  for b in $order; do
    bin=bin/ventop-ai-s1; [ $b = cand ] && bin=bin/ventop-ai-x32
    echo "== mcp r$r $b $(date +%T)"; taskset -c 2 python3 tools/bench.py $bin x32$b --only mcp > $R/G_mcp_c2_r${r}_$b.jsonl 2>&1
  done
done
pgrep -af ventop-ai | grep -v pgrep || true
echo DONE $(date +%T)
