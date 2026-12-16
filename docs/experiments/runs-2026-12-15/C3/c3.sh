#!/bin/bash
# C3 short confirmation. usage: c3.sh stream <round> | parity | mcp | tui <round>
# stream: odd rounds s3 first, even rounds s2 first. tui (ventuno-two): odd rounds s2 first, even b0 first.
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/C3; mkdir -p $R; unset EDGETOP_PROF EDGETOP_PROF_EVERY
step=$1; r=$2
case $step in
stream)
  if [ $((r % 2)) -eq 1 ]; then order="s3 s2"; else order="s2 s3"; fi
  for b in $order; do
    echo "$(date +%T) stream r$r $b"
    timeout 240 python3 tools/bench.py bin/ventop-ai-$b $b --quick --only stream > $R/B_stream_${b}_r$r.jsonl 2>&1
  done ;;
parity)
  echo "$(date +%T) parity 051 vs s3"
  timeout 120 python3 tools/parity.py bin/ventop-ai-051 bin/ventop-ai-s3 20 --proc gnome-shell > $R/P_parity_051_s3.txt 2>&1 ;;
mcp)
  echo "$(date +%T) mcp_compare 051 vs s3"
  timeout 240 python3 tools/mcp_compare.py bin/ventop-ai-051 bin/ventop-ai-s3 > $R/P_mcp_compare_051_s3.txt 2>&1 ;;
tui)
  if [ $((r % 2)) -eq 1 ]; then order="s2 b0"; else order="b0 s2"; fi
  for b in $order; do
    echo "$(date +%T) tui r$r $b"
    timeout 150 python3 tools/bench.py bin/ventop-ai-$b $b --only tui > $R/T_tui_${b}_r$r.jsonl 2>&1
  done ;;
esac
echo "$(date +%T) done $step $r rc=$?"
pgrep -fa 'ventop-ai-' | grep -v -e pgrep -e c3.sh || echo "clean"
