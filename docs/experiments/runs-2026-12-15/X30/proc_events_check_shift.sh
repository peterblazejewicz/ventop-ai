#!/usr/bin/env bash
# --proc lifecycle check: a tracked process that starts and exits must give "started" and
# "exited" events, and be listed while it runs. Usage: proc_events_check.sh <binary>
BIN=$(readlink -f "$1")
T=$(mktemp -d)
cp /bin/sleep "$T/vtrackme"
"$BIN" --stream 500 --duration 9 --proc vtrackme > "$T/out.ndjson" 2>/dev/null &
VT=$!
sleep 2.25; "$T/vtrackme" 2 & sleep 3; "$T/vtrackme" 1 & wait $VT
python3 - "$T/out.ndjson" <<'EOF'
import json, sys
for i, line in enumerate(open(sys.argv[1])):
    s = json.loads(line)
    tp = s.get("tracked_processes") or []
    ev = [(e["event"], e["name"]) for e in s.get("events", [])]
    print(f"{i*0.5:4.1f}s tracked={[p['name'] for p in tp]} events={ev}")
EOF
rm -rf "$T"
