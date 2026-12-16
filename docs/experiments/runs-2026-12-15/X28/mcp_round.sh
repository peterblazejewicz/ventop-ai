#!/bin/bash
# One round on one core: both builds x (diag, snap), 60 calls 1 s apart, hook off. Args: round core order
cd ~/develop/ventop-ai/exp-2026-12-15; R=runs/X28; r=$1; c=$2; shift 2
for b in "$@"; do for t in diag snap; do
  echo "$(date +%T) r$r c$c $b $t"
  timeout 120 python3 $R/x28mcp.py bin/ventop-ai-$b $c $t $R/M_r${r}_c${c}_${b}_$t; sleep 2
done; done; echo "$(date +%T) done"; pgrep -af "ventop-ai-(s1|x28)" || true
