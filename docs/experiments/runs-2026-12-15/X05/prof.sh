#!/bin/bash
cd ~/develop/ventop-ai/exp-2026-12-15
run() { EDGETOP_PROF=1 EDGETOP_PROF_EVERY=1 timeout 90 taskset -c $2 bin/ventop-ai-x05$1 --stream 1000 --duration $3 --proc gnome-shell >/dev/null 2>runs/X05/prof_${4}_$1.prof; }
run cand 2 60 big2; run base 2 60 big2
run base 5 40 little; run cand 5 40 little
echo DONE
