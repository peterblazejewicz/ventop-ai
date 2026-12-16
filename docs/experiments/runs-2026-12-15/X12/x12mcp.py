#!/usr/bin/env python3
"""X12 MCP driver: one pinned `--mcp` process, hook on, three request patterns in a row.

Usage: x12mcp.py <binary> <core> <out-prefix>
Writes <out-prefix>.prof (EDGETOP_PROF dumps, one per stdin line) and <out-prefix>.jsonl
(one line per call: pattern, tool, position, latency, dump index, response bytes).

Patterns (after 2 warm-up diag calls 1 s apart, not counted):
  a  bench.py: diag then snapshot at once, 1 s between rounds (30 rounds)
  b  back-to-back pairs alternating order: diag->snap, snap->diag, ... 1 s between pairs (30)
  c  single calls 1 s apart, alternating diag / snap (30)
"""
import json, os, subprocess, sys, time

BIN, CORE, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
N = int(os.environ.get("X12_N", "30"))
env = dict(os.environ, EDGETOP_PROF=OUT + ".prof", EDGETOP_PROF_EVERY="1")
p = subprocess.Popen(["taskset", "-c", CORE, BIN, "--mcp"], stdin=subprocess.PIPE,
                     stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env)
line_no = -1  # stdin line index = dump index (every line is one prof tick)
rid = 0
rows = []
D, S = "get_ai_diagnostics", "get_telemetry_snapshot"


def send(obj, expect_reply=True):
    global line_no
    line_no += 1
    t = time.monotonic()
    p.stdin.write((json.dumps(obj) + "\n").encode()); p.stdin.flush()
    if not expect_reply:
        return None, None
    line = p.stdout.readline()
    return time.monotonic() - t, line


def call(tool, pattern, pos):
    global rid
    rid += 1
    lat, line = send({"jsonrpc": "2.0", "id": rid, "method": "tools/call",
                      "params": {"name": tool, "arguments": {}}})
    json.loads(line)["result"]["content"][0]["text"]
    rows.append({"pattern": pattern, "tool": tool, "pos": pos, "lat_ms": round(lat * 1000, 3),
                 "dump": line_no, "resp_bytes": len(line)})


send({"jsonrpc": "2.0", "id": 0, "method": "initialize",
      "params": {"protocolVersion": "2024-11-05", "capabilities": {},
                 "clientInfo": {"name": "x12", "version": "0"}}})
send({"jsonrpc": "2.0", "method": "notifications/initialized"}, expect_reply=False)
for _ in range(2):
    time.sleep(1)
    call(D, "warm", "single")
time.sleep(1)
for i in range(N):
    call(D, "a", "first"); call(S, "a", "second"); time.sleep(1)
for i in range(N):
    first, second = (D, S) if i % 2 == 0 else (S, D)
    call(first, "b", "first"); call(second, "b", "second"); time.sleep(1)
for i in range(N):
    call(D if i % 2 == 0 else S, "c", "single"); time.sleep(1)
p.stdin.close()
_, status, ru = os.wait4(p.pid, 0)
with open(OUT + ".jsonl", "w") as f:
    for r in rows:
        f.write(json.dumps(r) + "\n")
    f.write(json.dumps({"process": True, "cpu_ms_total": round((ru.ru_utime + ru.ru_stime) * 1000, 1),
                        "maxrss_kb": ru.ru_maxrss, "status": status}) + "\n")
