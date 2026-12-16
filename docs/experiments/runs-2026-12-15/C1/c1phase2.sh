#!/bin/bash
# C1 phase 2 on ventuno-two: pinned MCP, parity, mcp_compare, proc events (250 ms off grid).
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/C1; export -n EDGETOP_PROF; unset EDGETOP_PROF EDGETOP_PROF_EVERY
for r in 1 2; do
  if [ $r = 1 ]; then order="x02 s1"; else order="s1 x02"; fi
  for core in 2 5; do
    for b in $order; do
      echo "$(date +%T) mcp r$r core$core $b"
      taskset -c $core python3 tools/bench.py bin/ventop-ai-$b $b --only mcp > $R/M_mcp30_core${core}_${b}_r$r.jsonl 2>&1
    done
  done
done
echo "$(date +%T) parity s1 vs 051"
python3 tools/parity.py bin/ventop-ai-051 bin/ventop-ai-s1 20 --proc gnome-shell > $R/P_parity_051_s1.txt 2>&1
echo "$(date +%T) parity s1 vs b0"
python3 tools/parity.py bin/ventop-ai-b0 bin/ventop-ai-s1 20 --proc gnome-shell > $R/P_parity_b0_s1.txt 2>&1
echo "$(date +%T) parity x02 vs s1"
python3 tools/parity.py bin/ventop-ai-x02 bin/ventop-ai-s1 20 --proc gnome-shell > $R/P_parity_x02_s1.txt 2>&1
echo "$(date +%T) mcp_compare"
python3 tools/mcp_compare.py bin/ventop-ai-051 bin/ventop-ai-s1 5 > $R/P_mcp_compare_051_s1.txt 2>&1
python3 tools/mcp_compare.py bin/ventop-ai-x02 bin/ventop-ai-s1 5 > $R/P_mcp_compare_x02_s1.txt 2>&1
for i in 1 2 3; do
  for b in x02 s1; do
    echo "$(date +%T) events $b $i"
    bash tools/proc_events_check_shift.sh bin/ventop-ai-$b > $R/E_events_${b}_$i.txt 2>&1
  done
done
echo "$(date +%T) phase2 done"
