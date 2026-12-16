#!/bin/bash
# X12 interleaved rounds on one board: 3 rounds x cores 2,5 x builds (order rotated per round).
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X12; mkdir -p $R
for r in 1 2 3; do
  case $r in 1) order="x12base x12 x12w";; 2) order="x12 x12w x12base";; 3) order="x12w x12base x12";; esac
  for core in 2 5; do
    for b in $order; do
      echo "$(date +%T) r$r core$core $b"
      timeout 300 python3 $R/x12mcp.py bin/ventop-ai-$b $core $R/M_r${r}_c${core}_$b
      sleep 2
    done
  done
done
echo "$(date +%T) done"
