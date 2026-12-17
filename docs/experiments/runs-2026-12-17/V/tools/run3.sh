#!/bin/bash
# Noise check: one repeat of --only stream, bench.py --quick, versions in the given order
. /home/arduino/develop/ventop-ai/exp-2026-12-17b/common.sh
exec >> $E/runs/$H-run3.log 2>&1
echo "START run3 $H order: $* $(date -u +%FT%TZ)"
for v in "$@"; do
  precheck || exit 2
  cond "before-$v"
  python3 -I $E/bench.py $E/$v/ventop-ai $v --quick --only stream > $E/runs/$H-run3-stream-$v.jsonl 2> $E/runs/$H-run3-stream-$v.err
  echo "RC $v $? $(date -u +%FT%TZ)"
  sleep 10
done
echo "DONE run3 $(date -u +%FT%TZ)"
