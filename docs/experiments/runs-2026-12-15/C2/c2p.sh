#!/bin/bash
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/C2; unset EDGETOP_PROF EDGETOP_PROF_EVERY
echo "$(date +%T) parity s2 vs 051"
python3 tools/parity.py bin/ventop-ai-051 bin/ventop-ai-s2 20 --proc gnome-shell > $R/P_parity_051_s2.txt 2>&1
echo "$(date +%T) parity s2 vs b0"
python3 tools/parity.py bin/ventop-ai-b0 bin/ventop-ai-s2 20 --proc gnome-shell > $R/P_parity_b0_s2.txt 2>&1
echo "$(date +%T) mcp_compare"
python3 tools/mcp_compare.py bin/ventop-ai-051 bin/ventop-ai-s2 5 > $R/P_mcp_compare_051_s2.txt 2>&1
for i in 1 2 3; do
  echo "$(date +%T) events s2 $i"
  bash tools/proc_events_check_shift.sh bin/ventop-ai-s2 > $R/E_events_s2_$i.txt 2>&1
done
echo done
