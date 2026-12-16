#!/bin/bash
# X31 phase 2b: guard bench.py --quick --only stream (2 rounds) and pinned MCP cpu2 (2 rounds), hook off.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X31; unset EDGETOP_PROF EDGETOP_PROF_EVERY
for r in 1 2; do
  if [ $r = 1 ]; then order="s1 x31"; else order="x31 s1"; fi
  for b in $order; do
    echo "$(date +%T) bench stream r$r $b"
    python3 tools/bench.py bin/ventop-ai-$b $b --quick --only stream > $R/G_stream_${b}_r$r.jsonl 2>&1
  done
  for b in $order; do
    echo "$(date +%T) mcp cpu2 r$r $b"
    taskset -c 2 python3 tools/bench.py bin/ventop-ai-$b $b --only mcp > $R/M_mcp30_core2_${b}_r$r.jsonl 2>&1
  done
done
echo "$(date +%T) p2b done"
