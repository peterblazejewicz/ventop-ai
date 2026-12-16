#!/usr/bin/env bash
# Pid churn: both builds stream side by side (--stream 500 --proc vtrackme) while short tracked
# processes start every 1.3 s (2 at once twice), launches 250 ms off the tick grid. Prints the
# started/exited pids per build.
B=$(readlink -f "$1"); C=$(readlink -f "$2")
T=$(mktemp -d)
cp /bin/sleep "$T/vtrackme"
"$B" --stream 500 --duration 24 --proc vtrackme > "$T/b.ndjson" 2>/dev/null &
VB=$!
"$C" --stream 500 --duration 24 --proc vtrackme > "$T/c.ndjson" 2>/dev/null &
VC=$!
sleep 2.25
for i in $(seq 1 12); do
  "$T/vtrackme" 0.7 &
  if [ $i = 4 ] || [ $i = 9 ]; then "$T/vtrackme" 1.6 & fi
  sleep 1.3
done
wait $VB $VC
python3 - "$T/b.ndjson" "$T/c.ndjson" <<'PY'
import json, sys
res = []
for f in sys.argv[1:]:
    st, ex = [], []
    for line in open(f):
        for e in json.loads(line).get("events", []):
            (st if e["event"] == "started" else ex).append(e["pid"])
    res.append((st, ex))
for lab, (st, ex) in zip(("base", "cand"), res):
    print(f"{lab}: started {len(st)} exited {len(ex)} started pids {st}")
print("same started pids:", res[0][0] == res[1][0], " same exited pids:", sorted(res[0][1]) == sorted(res[1][1]))
PY
rm -rf "$T"
