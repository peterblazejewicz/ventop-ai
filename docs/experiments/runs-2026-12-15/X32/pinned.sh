#!/bin/bash
# X32 pinned protocol, one round per call: (cpu2, cpu5) x (s1, s1x30, x32), 75 s --stream 1000
# --proc gnome-shell, hook on; order rotated per round. Analysis uses ticks 1-74 (whole run) and
# ticks 15-74 (60 windows after the one-off x32 kernel-thread re-checks at 5-9 s).
r=$1
cd ~/develop/ventop-ai/exp-2026-12-15
run() { EDGETOP_PROF=1 EDGETOP_PROF_EVERY=1 timeout 85 taskset -c $2 bin/ventop-ai-$1 --stream 1000 --duration 75 --proc gnome-shell >/dev/null 2>runs/X32/pin_c$2_r$3_$1.prof; }
case $r in 1) order="s1 s1x30 x32";; 2) order="s1x30 x32 s1";; *) order="x32 s1 s1x30";; esac
for c in 2 5; do for b in $order; do echo "== pin r$r cpu$c $b $(date +%T)"; run $b $c $r; done; done
pgrep -af ventop-ai | grep -v pgrep || true
echo DONE $(date +%T)
