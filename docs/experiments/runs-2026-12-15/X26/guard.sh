#!/bin/bash
# X26 guard: bench.py --quick --only stream, hook off, three builds, order rotated. usage: guard.sh <round>
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X26; r=$1
case $((r % 3)) in 1) order="x26base x26b1 x26b2";; 2) order="x26b1 x26b2 x26base";; 0) order="x26b2 x26base x26b1";; esac
for b in $order; do
  echo "$(date +%T) guard r$r stream $b"
  env -u EDGETOP_PROF python3 tools/bench.py bin/ventop-ai-$b $b --quick --only stream > $R/G_stream_${b}_r$r.jsonl 2>&1
done
echo "$(date +%T) guard r$r done"
