#!/bin/bash
# X34 parity: parity.py 20 s --proc gnome-shell, x34 (cand) vs x34base, hook off.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X34; unset EDGETOP_PROF EDGETOP_PROF_EVERY
echo "$(date +%T) parity x34base vs x34"
python3 tools/parity.py bin/ventop-ai-x34base bin/ventop-ai-x34 20 --proc gnome-shell > $R/P_parity_x34base_x34.txt 2>&1
echo "$(date +%T) parity done"
pgrep -fa 'ventop-ai-' | grep -v pgrep || echo "clean"
