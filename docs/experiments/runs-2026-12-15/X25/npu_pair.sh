#!/bin/bash
# NPU discovery parity: npu_probe_check.sh runs <probe> binary; <other> streams side by side,
# started 0.5 s later (after the probe's busy check, which matches '--proc llama-server').
# usage: npu_pair.sh <probe bin label> <other bin label> <tag>
cd ~/develop/ventop-ai/exp-2026-12-15
R=runs/X25
[ -e ~/develop/.board-lock ] && { echo "lock present"; cat ~/develop/.board-lock; exit 3; }
tools/npu_probe_check.sh bin/ventop-ai-$1 $R/N_$3_$1 > $R/N_$3_probe.log 2>&1 &
P=$!
sleep 0.5
bin/ventop-ai-$2 --stream 1000 --duration 95 --proc llama-server > $R/N_$3_$2-stream.ndjson 2>/dev/null &
O=$!
wait $P; wait $O
cat $R/N_$3_probe.log
