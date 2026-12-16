"""C4 summary: pinned MCP s3 vs s4 (bench.py --only mcp, 30 calls) and quick stream bench.
usage: python c4sum.py (in runs-2026-12-15/C4)"""
import glob, json, re, statistics as st
m = {}
for f in sorted(glob.glob("M_mcp30_core*_*_r*.jsonl")):
    c, b, r = re.match(r"M_mcp30_core(\d)_(\S+)_r(\d)\.jsonl", f).groups()
    for l in open(f):
        if not l.startswith("{"):
            continue
        d = json.loads(l); t = d["test"]; k = (c, b)
        if t == "mcp get_ai_diagnostics":
            m.setdefault(k, {}).setdefault("diag med", {})[r] = d["lat_ms_med"]
            m[k].setdefault("diag p90", {})[r] = d["lat_ms_p90"]
        elif t == "mcp get_telemetry_snapshot":
            m.setdefault(k, {}).setdefault("snap med", {})[r] = d["lat_ms_med"]
        elif t == "mcp process":
            m.setdefault(k, {}).setdefault("cpu ms (60 calls)", {})[r] = d["cpu_ms_total"]
            m[k].setdefault("fds end", {})[r] = d["rss_fd_end"][1]
for k in sorted(m):
    for t, v in m[k].items():
        vals = [v[r] for r in sorted(v)]
        print(f"cpu{k[0]} {k[1]} {t:18} r1..r{len(vals)} {vals} mean {st.mean(vals):.2f}")
print()
for f in sorted(glob.glob("B_stream_*_r1.jsonl")):
    for l in open(f):
        if l.startswith("{") and l.find('"test"') >= 0:
            d = json.loads(l)
            print(f"{d['label']} {d['test']:40} cpu ms/tick {d['cpu_ms_per_tick']:5} ticks {d['ticks']} fds@5 {d['rss_fd_tick5'][1]} maxrss {d['maxrss_kb']} gap {d['gap_ms_max']}")
