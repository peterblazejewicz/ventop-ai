#!/bin/bash
# X30 pinned protocol: 3 rounds x (cpu2, cpu5) x (base, cand), 60 s --stream 1000 --proc gnome-shell.
cd ~/develop/ventop-ai/exp-2026-12-15
run() { EDGETOP_PROF=1 EDGETOP_PROF_EVERY=1 timeout 100 taskset -c $2 bin/ventop-ai-x30$1 --stream 1000 --duration 60 --proc gnome-shell >/dev/null 2>runs/X30/pin_c$2_r$3_$1.prof; }
for r in 1 2 3; do
  if [ $r = 2 ]; then order="cand base"; else order="base cand"; fi
  for c in 2 5; do for b in $order; do echo "== pin r$r cpu$c $b $(date +%T)"; run $b $c $r; done; done
done
echo DONE $(date +%T)
