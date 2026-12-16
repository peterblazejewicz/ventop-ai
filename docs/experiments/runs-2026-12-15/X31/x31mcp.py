#!/usr/bin/env python3
"""X31 MCP summary: S_* (get_telemetry_snapshot 1 s apart, hook on) sysinfo + cpu.stat per call,
and M_* / G_* guard (bench.py, hook off). usage: x31mcp.py <dir>"""
import glob, json, os, re, statistics as st, sys
from collections import defaultdict
D = sys.argv[1]
print("== MCP get_telemetry_snapshot x30, hook on: per window (one call each)")
for core in ("2", "5"):
    for r in ("1", "2"):
        out = []
        for b in ("s1", "x31"):
            f = os.path.join(D, f"S_r{r}_core{core}_{b}.ndjson")
            if not os.path.exists(f): continue
            rows = [json.loads(l) for l in open(f) if l.startswith('{"edgetop_prof"')]
            rows = [x for x in rows if x["ticks"]][1:]
            T = sum(x["ticks"] for x in rows); sec = defaultdict(lambda: [0, 0])
            for x in rows:
                for p, v in x["sections"].items():
                    sec[p][0] += v["n"]; sec[p][1] += v["cpu_us"]
            tgt = {k.split("/")[-1]: v for k, v in sec.items() if k.endswith("/sysinfo") or k.endswith("/cpu.stat")}
            s = sum(v[1] for v in tgt.values()) / T
            pc = [x["proc_cpu_us"] / x["ticks"] for x in rows]
            out.append((b, T, {k: (v[0] / T, v[1] / max(v[0], 1)) for k, v in tgt.items()}, s, st.mean(pc), st.median(pc)))
        for b, T, tgt, s, m, md in out:
            print(f"  cpu{core} r{r} {b:4} windows {T}: " + "; ".join(f"{k} n/call {n:.2f} per-occ {c:.0f}" for k, (n, c) in sorted(tgt.items())) + f"; sum {s:.0f}; proc CPU per call mean {m:.0f} median {md:.0f}")
        if len(out) == 2:
            print(f"  cpu{core} r{r} delta sum {out[1][3]-out[0][3]:+.0f}, proc CPU mean {out[1][4]-out[0][4]:+.0f} median {out[1][5]-out[0][5]:+.0f}")
print("== guard bench.py --quick --only stream (hook off), cpu_ms_per_tick / bytes_per_tick / maxrss_kb")
for r in ("1", "2", "3", "4"):
    for b in ("s1", "x31"):
        f = os.path.join(D, f"G_stream_{b}_r{r}.jsonl")
        if not os.path.exists(f): continue
        for l in open(f):
            d = json.loads(l)
            if d.get("test", "").startswith("stream"):
                print(f"  r{r} {b:4} {d['test']:36} cpu_ms/tick {d['cpu_ms_per_tick']:6.2f}  cpu% {d['cpu_pct_one_core']:5.2f}  ticks {d['ticks']:3}  bytes/tick {d['bytes_per_tick']}  maxrss {d['maxrss_kb']}  rss_fd5 {d['rss_fd_tick5']}")
print("== pinned MCP cpu2 (bench.py --only mcp, hook off)")
for r in ("1", "2"):
    for b in ("s1", "x31"):
        f = os.path.join(D, f"M_mcp30_core2_{b}_r{r}.jsonl")
        if not os.path.exists(f): continue
        vals = {}
        for l in open(f):
            d = json.loads(l)
            t = d.get("test", "")
            if t == "mcp get_ai_diagnostics": vals["diag med/p90"] = (d["lat_ms_med"], d["lat_ms_p90"])
            elif t == "mcp get_telemetry_snapshot": vals["snap med"] = d["lat_ms_med"]
            elif t == "mcp process": vals["CPU ms"] = d.get("cpu_ms_total")
        print(f"  r{r} {b:4} {vals}")
