#!/bin/bash
cd ~/develop/ventop-ai/exp-2026-12-15
for r in 1 2 3; do
  if [ $r = 2 ]; then order="cand base"; else order="base cand"; fi
  for b in $order; do
    if pgrep -x ventop-ai >/dev/null || pgrep -f "bin/ventop-ai-" | grep -v $$ >/dev/null; then echo "other ventop-ai running, waiting" >&2; sleep 20; fi
    echo "== r$r $b $(date +%T) load $(cut -d" " -f1 /proc/loadavg)"
    python3 tools/bench.py bin/ventop-ai-x05$b x05$b --quick --only stream > runs/X05/int_r${r}_$b.jsonl 2>&1
  done
done
echo DONE $(date +%T)
