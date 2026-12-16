#!/bin/bash
# $1 pass $2 label
cd ~/develop/ventop-ai/exp-2026-12-15; unset EDGETOP_PROF EDGETOP_PROF_EVERY
python3 tools/bench.py bin/ventop-ai-$2 $2 --quick > runs/C2/B_p$1_$2.jsonl 2>&1
echo done $2 $(date +%T)
