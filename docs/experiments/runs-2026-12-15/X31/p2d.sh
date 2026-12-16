#!/bin/bash
# X31 phase 2d: guard recheck, bench.py --quick --only stream rounds 3 and 4 (hook off), and the
# per-tick process CPU of each --stream 200 run from /proc (which cores it ran on: psr samples).
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X31; unset EDGETOP_PROF EDGETOP_PROF_EVERY
for r in 3 4; do
  if [ $r = 3 ]; then order="s1 x31"; else order="x31 s1"; fi
  for b in $order; do
    echo "$(date +%T) bench stream r$r $b"
    ( python3 tools/bench.py bin/ventop-ai-$b $b --quick --only stream > $R/G_stream_${b}_r$r.jsonl 2>&1 ) &
    BP=$!
    : > $R/G_psr_${b}_r$r.txt
    while kill -0 $BP 2>/dev/null; do
      ps -o psr=,args= -C ventop-ai-$b 2>/dev/null | grep -- "--stream" | sed "s/^/$(date +%s) /" >> $R/G_psr_${b}_r$r.txt
      sleep 1
    done
  done
done
echo "$(date +%T) p2d done"
