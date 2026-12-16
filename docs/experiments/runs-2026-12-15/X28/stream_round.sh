#!/bin/bash
# Stream 60 s --stream 1000 pinned, hook on, both builds in the given order. Args: round core order
cd ~/develop/ventop-ai/exp-2026-12-15; R=runs/X28; r=$1; c=$2; shift 2
for b in "$@"; do
  echo "$(date +%T) r$r c$c $b"
  EDGETOP_PROF=$R/S_r${r}_c${c}_$b.ndjson EDGETOP_PROF_EVERY=1 timeout 75 taskset -c $c bin/ventop-ai-$b --stream 1000 --duration 60 > $R/S_r${r}_c${c}_$b.out 2>/dev/null
  sleep 2
done; echo "$(date +%T) done"; pgrep -af "ventop-ai-(s1|x28)" || true
