#!/usr/bin/env python3
"""X14 guard summary: G_stream_* (bench.py --quick --only stream) and M_mcp30_core2_* (bench.py
--only mcp, taskset -c 2), hook off, s2 vs x14. usage: x14guard.py <dir>"""
import json, os, sys
D = sys.argv[1]
print("== bench.py --quick --only stream (hook off)")
for r in ("1", "2"):
    for b in ("s2", "x14"):
        f = os.path.join(D, f"G_stream_{b}_r{r}.jsonl")
        if not os.path.exists(f): continue
        for l in open(f):
            d = json.loads(l)
            if d.get("test", "").startswith("stream"):
                print(f"  r{r} {b:4} {d['test']:36} cpu_ms/tick {d['cpu_ms_per_tick']:6.2f}  ticks {d['ticks']:3}  maxrss {d['maxrss_kb']}  rss_fd5 {d['rss_fd_tick5']}  gap_max {d['gap_ms_max']}")
print("== pinned MCP cpu2, 30 rounds (bench.py --only mcp, hook off)")
for r in ("1", "2"):
    for b in ("s2", "x14"):
        f = os.path.join(D, f"M_mcp30_core2_{b}_r{r}.jsonl")
        if not os.path.exists(f): continue
        v = {}
        for l in open(f):
            d = json.loads(l); t = d.get("test", "")
            if t == "mcp get_ai_diagnostics": v["diag med/p90 ms"] = (d["lat_ms_med"], d["lat_ms_p90"])
            elif t == "mcp get_telemetry_snapshot": v["snap med ms"] = d["lat_ms_med"]
            elif t == "mcp process": v["process CPU ms"] = d.get("cpu_ms_total"); v["fds end"] = d.get("rss_fd_end")
        print(f"  r{r} {b:4} {v}")
