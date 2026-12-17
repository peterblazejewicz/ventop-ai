#!/bin/bash
# Run 2 (pinned MCP, like M1): taskset -c 0 / -c 5 python3 bench.py --quick --only mcp, 2 rounds
. /home/arduino/develop/ventop-ai/exp-2026-12-17b/common.sh
exec >> $E/runs/$H-run2.log 2>&1
echo "START run2 $H $(date -u +%FT%TZ)"
for r in 1 2; do
  if [ $r -eq 1 ]; then order="v0.5.1 v0.6.0 v0.7.0"; else order="v0.7.0 v0.6.0 v0.5.1"; fi
  for core in 0 5; do
    for v in $order; do
      precheck || exit 2
      cond "r$r-core$core-$v"
      timeout 120 taskset -c $core python3 -I $E/bench.py $E/$v/ventop-ai $v --quick --only mcp > $E/runs/$H-run2-core$core-$v-r$r.jsonl 2> $E/runs/$H-run2-core$core-$v-r$r.err
      echo "RC r$r core$core $v $? $(date -u +%FT%TZ)"
      sleep 5
    done
  done
done
echo "DONE run2 $(date -u +%FT%TZ)"
