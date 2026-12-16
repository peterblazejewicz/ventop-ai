#!/bin/bash
# X30 parity: parity.py, strict side by side, proc_events_check (250 ms off grid) x3 per build, churn x2.
cd ~/develop/ventop-ai/exp-2026-12-15
B=bin/ventop-ai-x30base; C=bin/ventop-ai-x30cand
echo "== parity $(date +%T)"; python3 tools/parity.py $B $C 20 --proc gnome-shell > runs/X30/parity_proc.txt 2>&1
echo "== sbs $(date +%T)"; python3 runs/X30/sbs.py $B $C 30 gnome-shell > runs/X30/sbs_compare.txt 2>&1
for i in 1 2 3; do
  if [ $i = 2 ]; then order="cand base"; else order="base cand"; fi
  for b in $order; do echo "== events $i $b $(date +%T)"; bash runs/X30/proc_events_check_shift.sh bin/ventop-ai-x30$b > runs/X30/events_shift_${b}_$i.txt 2>&1; done
done
for i in 1 2; do echo "== churn $i $(date +%T)"; bash runs/X30/churn.sh $B $C > runs/X30/churn_$i.txt 2>&1; done
echo DONE $(date +%T)
