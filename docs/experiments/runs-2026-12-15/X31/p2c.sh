#!/bin/bash
# X31 phase 2c: parity, mcp_compare, 30-tick CPU/memory side by side, live unit tests, proc events.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X31; unset EDGETOP_PROF EDGETOP_PROF_EVERY
echo "$(date +%T) parity s1 vs x31"
python3 tools/parity.py bin/ventop-ai-s1 bin/ventop-ai-x31 20 --proc gnome-shell > $R/P_parity_s1_x31.txt 2>&1
echo "$(date +%T) mcp_compare"
python3 tools/mcp_compare.py bin/ventop-ai-s1 bin/ventop-ai-x31 5 > $R/P_mcp_compare_s1_x31.txt 2>&1
echo "$(date +%T) cpumem side by side 31 s"
python3 $R/cpumem_sbs.py bin/ventop-ai-s1 bin/ventop-ai-x31 31 > $R/P_cpumem_sbs.txt 2>&1
echo "$(date +%T) live unit tests on the board"
bin/ventop-ai-x31-libtest --test-threads 1 cpu_mem core_usage meminfo direct_tracking > $R/P_libtest.txt 2>&1
for i in 1 2 3; do
  for b in s1 x31; do
    echo "$(date +%T) events $b $i"
    bash tools/proc_events_check_shift.sh bin/ventop-ai-$b > $R/E_events_${b}_$i.txt 2>&1
  done
done
echo "$(date +%T) p2c done"
