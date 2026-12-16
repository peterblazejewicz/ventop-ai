#!/bin/bash
# S6A driver: round 1, round 2, parity, one after another (one ventop-ai process at a time).
cd ~/develop/ventop-ai/exp-2026-12-15
bash tools/s6a_round.sh 1 >> runs/S6A/round1.log 2>&1
bash tools/s6a_round.sh 2 >> runs/S6A/round2.log 2>&1
bash tools/s6a_parity.sh >> runs/S6A/parity.log 2>&1
echo "$(date +%T) all done" >> runs/S6A/all.log
