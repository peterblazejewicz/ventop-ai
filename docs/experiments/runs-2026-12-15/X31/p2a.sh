#!/bin/bash
# X31 phase 2a: MCP get_telemetry_snapshot 30 calls 1 s apart, hook on, pinned cpu2/cpu5, 2 rounds.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X31; export EDGETOP_PROF_EVERY=1
for r in 1 2; do
  if [ $r = 1 ]; then order="s1 x31"; else order="x31 s1"; fi
  for core in 2 5; do
    for b in $order; do
      echo "$(date +%T) mcp-snap prof r$r core$core $b"
      python3 $R/mcpgen.py get_telemetry_snapshot 30 | taskset -c $core env EDGETOP_PROF=$R/S_r${r}_core${core}_$b.ndjson bin/ventop-ai-$b --mcp > /dev/null 2>&1
      sleep 2
    done
  done
done
echo "$(date +%T) p2a done"
