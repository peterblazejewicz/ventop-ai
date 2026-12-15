#!/bin/bash
cd ~/develop/ventop-ai/exp-2026-12-15
for r in 4 5; do
  if [ $r = 4 ]; then order="cand base"; else order="base cand"; fi
  for b in $order; do
    echo "== r$r $b $(date +%T) load $(cut -d" " -f1 /proc/loadavg)"
    python3 tools/bench.py bin/ventop-ai-x05$b x05$b --only stream > runs/X05/long_r${r}_$b.jsonl 2>&1
  done
done
echo DONE $(date +%T)
