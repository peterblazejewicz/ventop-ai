#!/bin/bash
# C4 confirmation of s4 (s3 + X26 B2) on ventuno-one, hook off.
# usage: c4.sh mcp <round> | parity | mcpcmp | stream
# mcp: pinned bench.py --only mcp (30 calls), cpu2 and cpu5; odd rounds s3 first, even rounds s4 first.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/C4; mkdir -p $R; unset EDGETOP_PROF EDGETOP_PROF_EVERY
step=$1; r=$2
case $step in
mcp)
  if [ $((r % 2)) -eq 1 ]; then order="s3 s4"; else order="s4 s3"; fi
  for core in 2 5; do
    for b in $order; do
      echo "$(date +%T) mcp r$r core$core $b"
      timeout 120 taskset -c $core python3 tools/bench.py bin/ventop-ai-$b $b --only mcp > $R/M_mcp30_core${core}_${b}_r$r.jsonl 2>&1
    done
  done ;;
parity)
  echo "$(date +%T) parity s3 vs s4"
  timeout 120 python3 tools/parity.py bin/ventop-ai-s3 bin/ventop-ai-s4 20 --proc gnome-shell > $R/P_parity_s3_s4.txt 2>&1
  sleep 2
  # same side-by-side run with raw stdout kept, to measure the power difference in mW
  echo "$(date +%T) pair s3 + s4 raw"
  timeout 60 bin/ventop-ai-s3 --stream 1000 --duration 20 --proc gnome-shell > $R/P_pair_s3.ndjson 2>/dev/null &
  timeout 60 bin/ventop-ai-s4 --stream 1000 --duration 20 --proc gnome-shell > $R/P_pair_s4.ndjson 2>/dev/null &
  wait ;;
mcpcmp)
  echo "$(date +%T) mcp_compare 051 vs s4"
  timeout 240 python3 tools/mcp_compare.py bin/ventop-ai-051 bin/ventop-ai-s4 > $R/P_mcp_compare_051_s4.txt 2>&1 ;;
stream)
  for b in s3 s4; do
    echo "$(date +%T) stream $b"
    timeout 240 python3 tools/bench.py bin/ventop-ai-$b $b --quick --only stream > $R/B_stream_${b}_r1.jsonl 2>&1
  done ;;
esac
echo "$(date +%T) done $step $r"
pgrep -fa 'ventop-ai-' | grep -v -e pgrep -e c4.sh || echo "clean"
