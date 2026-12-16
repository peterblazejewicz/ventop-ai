#!/usr/bin/env bash
# Pid churn without the fork-to-exec race: the launcher is a copy of bash named vtrackme and its
# children are subshells (no exec), so every child has comm vtrackme from fork on. Both builds
# stream side by side (--stream 500 --proc vtrackme); 12 children of 0.7 s every 1.3 s, 2 more of
# 1.6 s. Prints the started/exited pids per build.
B=$(readlink -f "$1"); C=$(readlink -f "$2")
T=$(mktemp -d)
cp /bin/bash "$T/vtrackme"; mkfifo "$T/f"
"$B" --stream 500 --duration 24 --proc vtrackme > "$T/b.ndjson" 2>/dev/null &
VB=$!
"$C" --stream 500 --duration 24 --proc vtrackme > "$T/c.ndjson" 2>/dev/null &
VC=$!
"$T/vtrackme" -c 'exec 9<>"$1"; read -t 2.25 -u 9; for ((i=1;i<=12;i++)); do ( read -t 0.7 -u 9 ) & if ((i==4 || i==9)); then ( read -t 1.6 -u 9 ) & fi; read -t 1.3 -u 9; done; wait' x "$T/f"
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
