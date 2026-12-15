cd ~/develop/ventop-ai/exp-2026-12-15
r=$1
for b in b0 x02; do
  env -u EDGETOP_PROF python3 tools/bench.py bin/ventop-ai-$b $b --quick --only stream > runs/x02/A_stream_${b}_r$r.jsonl 2>&1
done
for b in b0 x02; do
  env -u EDGETOP_PROF taskset -c 2 python3 tools/bench.py bin/ventop-ai-$b $b --only mcp > runs/x02/A_mcp30_core2_${b}_r$r.jsonl 2>&1
done
