#!/usr/bin/env bash
# NPU probe check: a short, typical NPU job (llama-server with the lab's 270M smoke model on HTP0,
# three small completions) recorded by ventop-ai at 1 s. Run as arduino on a Ventuno Q.
# Usage: npu_probe_check.sh <ventop-ai binary> <out prefix>
set -u
BIN=$(readlink -f "$1"); OUT=$2
N=/home/arduino/develop/npu-smoke; L=$N/llamacpp-20260929; M=$N/functiongemma-v7j43-q8_0.gguf
LOCK=/home/arduino/develop/.board-lock
if [ -e "$LOCK" ]; then echo "board lock present:"; cat "$LOCK"; exit 3; fi
if pgrep -f 'llama-(server|bench|cli)' >/dev/null; then echo "NPU busy"; exit 3; fi
printf 'who: claude-code (ventop-ai overhead session)\ntask: NPU probe check, llama-server 270M on HTP0, about 2 min\nuntil: %s\n' \
  "$(date -d '+10 min' '+%Y-%m-%d %H:%M %Z')" > "$LOCK"

"$BIN" --stream 1000 --duration 95 --proc llama-server > "$OUT-stream.ndjson" 2>/dev/null &
VT=$!
sleep 3
LD_LIBRARY_PATH=$L/pkg-snapdragon/lib:$L/shim ADSP_LIBRARY_PATH="$L/pkg-snapdragon/lib;/usr/lib/dsp/cdsp" \
  timeout 120 "$L/pkg-snapdragon/bin/llama-server" -m "$M" -dev HTP0 -ngl 99 -t 4 -fa on -c 2048 \
  --host 127.0.0.1 --port 18080 > "$OUT-server.log" 2>&1 &
SRV=$!
for i in $(seq 1 60); do curl -sf http://127.0.0.1:18080/health >/dev/null && break; sleep 1; done
echo "server ready after ${i}s"
sleep 8
"$BIN" --json > "$OUT-user.json" 2>/dev/null
sudo -n "$BIN" --json > "$OUT-root.json" 2>/dev/null
for q in 1 2 3; do
  curl -s http://127.0.0.1:18080/completion -H 'Content-Type: application/json' \
    -d '{"prompt":"Write a short story about a robot that learns to paint. Once upon a time","n_predict":256}' \
    | jq -c '{tokens_predicted, timings: {prompt_per_second: .timings.prompt_per_second, predicted_per_second: .timings.predicted_per_second}}'
  sleep 6
done
sleep 10
kill $SRV 2>/dev/null; wait $SRV 2>/dev/null
wait $VT
rm -f "$LOCK"
pgrep -fa '[l]lama-server' || echo "llama-server gone, lock removed"
