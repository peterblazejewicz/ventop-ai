#!/bin/bash
# X34 guard, hook off: bench.py --quick --only stream (1 round) and pinned MCP cpu2 (30 calls), base first.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X34; unset EDGETOP_PROF EDGETOP_PROF_EVERY
for b in x34base x34; do
  echo "$(date +%T) bench stream $b"
  python3 tools/bench.py bin/ventop-ai-$b $b --quick --only stream > $R/G_stream_$b.jsonl 2>&1
done
for b in x34base x34; do
  echo "$(date +%T) mcp cpu2 $b"
  taskset -c 2 python3 tools/bench.py bin/ventop-ai-$b $b --only mcp > $R/M_mcp30_core2_$b.jsonl 2>&1
done
echo "$(date +%T) guard done"
pgrep -fa 'ventop-ai-' | grep -v pgrep || echo "clean"
