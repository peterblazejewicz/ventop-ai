#!/bin/bash
cd ~/develop/ventop-ai/exp-2026-12-15
while pgrep -f runs/X05/long.sh >/dev/null; do sleep 5; done
run() { EDGETOP_PROF=1 EDGETOP_PROF_EVERY=1 timeout 100 taskset -c $2 bin/ventop-ai-x05$1 --stream 1000 --duration 60 --proc gnome-shell >/dev/null 2>runs/X05/pin_c$2_r$3_$1.prof; }
for r in 1 2 3; do
  if [ $r = 2 ]; then order="cand base"; else order="base cand"; fi
  for c in 2 5; do for b in $order; do echo "== pin r$r cpu$c $b $(date +%T)"; run $b $c $r; done; done
done
for r in 1 2 3; do
  if [ $r = 2 ]; then order="cand base"; else order="base cand"; fi
  for b in $order; do echo "== mcp r$r $b $(date +%T)"; env -u EDGETOP_PROF taskset -c 2 python3 tools/bench.py bin/ventop-ai-x05$b x05$b --only mcp > runs/X05/mcp30_core2_${b}_r$r.jsonl 2>&1; done
done
echo DONE $(date +%T)
