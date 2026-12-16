#!/bin/bash
# X32 parity (s1 vs x32): parity.py 20 s --proc gnome-shell, strict side by side 30 s gnome-shell and
# 20 s ksoftirqd (kernel threads matched by comm), proc_events_check_shift x3 per build, churn_nox x3.
cd ~/develop/ventop-ai/exp-2026-12-15
B=bin/ventop-ai-s1; C=bin/ventop-ai-x32; R=runs/X32
echo "== parity $(date +%T)"; python3 tools/parity.py $B $C 20 --proc gnome-shell > $R/P_parity_proc.txt 2>&1
echo "== sbs gnome-shell $(date +%T)"; python3 $R/sbs.py $B $C 30 gnome-shell > $R/P_sbs_gnome.txt 2>&1
echo "== sbs ksoftirqd $(date +%T)"; python3 $R/sbs.py $B $C 20 ksoftirqd > $R/P_sbs_ksoftirqd.txt 2>&1
for i in 1 2 3; do
  if [ $i = 2 ]; then order="x32 s1"; else order="s1 x32"; fi
  for b in $order; do echo "== events $i $b $(date +%T)"; bash $R/proc_events_check_shift.sh bin/ventop-ai-$b > $R/E_events_shift_${b}_$i.txt 2>&1; done
done
for i in 1 2 3; do echo "== churn_nox $i $(date +%T)"; bash $R/churn_nox.sh $B $C > $R/E_churn_nox_$i.txt 2>&1; done
pgrep -af ventop-ai | grep -v pgrep || true
echo DONE $(date +%T)
