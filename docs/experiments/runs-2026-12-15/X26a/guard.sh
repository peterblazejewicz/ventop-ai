#!/bin/bash
# X26a guard: bench.py --quick --only stream, hook off, base and candidate. usage: guard.sh <round>
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X26a; r=$1
if [ $((r % 2)) -eq 1 ]; then order="x26abase x26a"; else order="x26a x26abase"; fi
for b in $order; do
  echo "$(date +%T) guard r$r stream $b"
  env -u EDGETOP_PROF -u EDGETOP_PROF_EVERY python3 tools/bench.py bin/ventop-ai-$b $b --quick --only stream > $R/G_stream_${b}_r$r.jsonl 2>&1
done
echo "$(date +%T) guard r$r done"
