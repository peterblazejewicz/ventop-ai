#!/bin/bash
# X14 parity: parity.py 20 s --proc gnome-shell and mcp_compare.py, s2 vs x14, hook off.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X14; unset EDGETOP_PROF EDGETOP_PROF_EVERY
echo "$(date +%T) parity s2 vs x14"
python3 tools/parity.py bin/ventop-ai-s2 bin/ventop-ai-x14 20 --proc gnome-shell > $R/P_parity_s2_x14.txt 2>&1
echo "$(date +%T) mcp_compare s2 vs x14"
python3 tools/mcp_compare.py bin/ventop-ai-s2 bin/ventop-ai-x14 5 > $R/P_mcp_compare_s2_x14.txt 2>&1
echo "$(date +%T) parity done"
pgrep -fa 'ventop-ai-' | grep -v pgrep || echo "clean"
