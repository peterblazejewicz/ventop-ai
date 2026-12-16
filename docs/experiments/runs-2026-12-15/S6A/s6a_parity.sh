#!/bin/bash
# S6A parity: parity.py 20 s --proc gnome-shell, s5 vs s6, hook off.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/S6A; unset EDGETOP_PROF EDGETOP_PROF_EVERY
echo "$(date +%T) parity s5 vs s6 fan1=$(cat /sys/class/hwmon/hwmon0/fan1_input)"
python3 tools/parity.py bin/ventop-ai-s5 bin/ventop-ai-s6 20 --proc gnome-shell > $R/P_parity_s5_s6.txt 2>&1
echo "$(date +%T) parity done fan1=$(cat /sys/class/hwmon/hwmon0/fan1_input)"
pgrep -fa 'ventop-ai-' | grep -v pgrep || echo "clean"
