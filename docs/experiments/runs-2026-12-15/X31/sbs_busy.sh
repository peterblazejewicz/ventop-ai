#!/bin/bash
# X31: strict tracked-process side by side with a light tracked process (short work bursts, about
# 10 % of one core), so tracked cpu_pct is non-zero and depends on ncpus.
cd ~/develop/ventop-ai/exp-2026-12-15
T=$(mktemp -d); cp /bin/bash $T/vbusyx31
$T/vbusyx31 -c 'end=$((SECONDS+26)); while [ $SECONDS -lt $end ]; do i=0; while [ $i -lt 400 ]; do i=$((i+1)); done; sleep 0.1; done' &
BP=$!
sleep 1
python3 runs/X31/sbs.py bin/ventop-ai-s1 bin/ventop-ai-x31 20 vbusyx31
timeout 8 bin/ventop-ai-x31 --stream 1000 --duration 3 --proc vbusyx31 | python3 -c "
import json,sys
for l in sys.stdin:
    d=json.loads(l); print('x31 tracked', [(p['name'], p['cpu_pct'], p['big_cores_cpu_pct'], p['little_cores_cpu_pct']) for p in d['tracked_processes']])"
kill $BP 2>/dev/null; wait $BP 2>/dev/null; rm -rf $T
