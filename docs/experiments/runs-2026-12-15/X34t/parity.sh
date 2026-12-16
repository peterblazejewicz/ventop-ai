#!/bin/bash
# X34t parity: parity.py 20 s --proc gnome-shell, x34t (cand) vs x34tbase, hook off.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X34t; unset EDGETOP_PROF EDGETOP_PROF_EVERY
echo "$(date +%T) parity x34tbase vs x34t"
python3 tools/parity.py bin/ventop-ai-x34tbase bin/ventop-ai-x34t 20 --proc gnome-shell > $R/P_parity_x34tbase_x34t.txt 2>&1
echo "$(date +%T) parity done"
pgrep -fa 'ventop-ai-' | grep -v pgrep || echo "clean"
