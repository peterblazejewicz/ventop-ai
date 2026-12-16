#!/bin/bash
cd ~/develop/ventop-ai/exp-2026-12-15; unset EDGETOP_PROF EDGETOP_PROF_EVERY
python3 tools/bench.py bin/ventop-ai-$2 $2 --only tui > runs/C2/T_$2_$1.jsonl 2>&1
echo done $2 $1 $(date +%T); tail -1 runs/C2/T_$2_$1.jsonl
