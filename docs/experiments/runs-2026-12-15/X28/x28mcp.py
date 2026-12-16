#!/usr/bin/env python3
"""X28 MCP driver: one pinned `--mcp` process, single tool calls 1 s apart.

Usage: x28mcp.py <binary> <core> <tool: diag|snap> <out-prefix> [prof]
Writes <out-prefix>.jsonl (one line per call: latency ms, dump index) and, with `prof`,
<out-prefix>.prof (EDGETOP_PROF dumps, one per stdin line). X28_N calls (default 60) after
2 warm-up calls. X28_STRACE=<file> runs the process under strace (unpinned strace).
"""
import json, os, subprocess, sys, time

BIN, CORE, TOOL, OUT = sys.argv[1:5]
PROF = len(sys.argv) > 5 and sys.argv[5] == "prof"
N = int(os.environ.get("X28_N", "60"))
tool = {"diag": "get_ai_diagnostics", "snap": "get_telemetry_snapshot"}[TOOL]
env = dict(os.environ)
if PROF:
    env.update(EDGETOP_PROF=OUT + ".prof", EDGETOP_PROF_EVERY="1")
cmd = ["taskset", "-c", CORE, BIN, "--mcp"]
if os.environ.get("X28_STRACE"):
    cmd = ["strace", "-f", "-ttt", "-yy", "--seccomp-bpf", "-e", "trace=pread64,write",
           "-o", os.environ["X28_STRACE"]] + cmd
p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                     stderr=subprocess.DEVNULL, env=env)
line_no, rid, rows = -1, 0, []


def send(obj, reply=True):
    global line_no
    line_no += 1
    t = time.monotonic()
    p.stdin.write((json.dumps(obj) + "\n").encode()); p.stdin.flush()
    if not reply:
        return None, None
    line = p.stdout.readline()
    return time.monotonic() - t, line


def call(kind):
    global rid
    rid += 1
    lat, line = send({"jsonrpc": "2.0", "id": rid, "method": "tools/call",
                      "params": {"name": tool, "arguments": {}}})
    json.loads(line)["result"]["content"][0]["text"]
    rows.append({"kind": kind, "tool": TOOL, "lat_ms": round(lat * 1000, 3), "dump": line_no,
                 "wall_end": time.time()})


send({"jsonrpc": "2.0", "id": 0, "method": "initialize",
      "params": {"protocolVersion": "2024-11-05", "capabilities": {},
                 "clientInfo": {"name": "x28", "version": "0"}}})
send({"jsonrpc": "2.0", "method": "notifications/initialized"}, reply=False)
for _ in range(2):
    time.sleep(1); call("warm")
for _ in range(N):
    time.sleep(1); call("single")
p.stdin.close()
_, status, ru = os.wait4(p.pid, 0)
with open(OUT + ".jsonl", "w") as f:
    for r in rows:
        f.write(json.dumps(r) + "\n")
    f.write(json.dumps({"process": True, "cpu_ms_total": round((ru.ru_utime + ru.ru_stime) * 1000, 1),
                        "maxrss_kb": ru.ru_maxrss, "status": status}) + "\n")
