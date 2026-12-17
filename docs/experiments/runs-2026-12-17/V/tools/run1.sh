#!/bin/bash
# Run 1 (table, like V1): bench.py --quick, all modes, versions in the given order
. /home/arduino/develop/ventop-ai/exp-2026-12-17b/common.sh
exec >> $E/runs/$H-run1.log 2>&1
echo "START run1 $H order: $* $(date -u +%FT%TZ)"
for v in "$@"; do
  precheck || exit 2
  cond "before-$v"
  echo "VERSION $v: $($E/$v/ventop-ai --version)"
  python3 -I $E/bench.py $E/$v/ventop-ai $v --quick > $E/runs/$H-run1-$v.jsonl 2> $E/runs/$H-run1-$v.err
  echo "RC $v $? $(date -u +%FT%TZ)"
  cond "after-$v"
  sleep 10
done
echo "DONE run1 $(date -u +%FT%TZ)"
