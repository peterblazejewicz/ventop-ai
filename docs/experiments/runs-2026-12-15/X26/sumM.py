"""X26 B2 pinned MCP summary: bench.py --only mcp (30 rounds) per core, build and round.
usage: sumM.py <dir>"""
import glob, json, os, re, statistics as st, sys
D = sys.argv[1]
m = {}
for f in sorted(glob.glob(os.path.join(D, "M_mcp30_core*_*_r*.jsonl"))):
    c, b, r = re.match(r"M_mcp30_core(\d)_(\S+)_r(\d)\.jsonl", os.path.basename(f)).groups()
    for l in open(f):
        if not l.startswith("{"):
            continue
        d = json.loads(l)
        t = d["test"]
        if t == "mcp get_ai_diagnostics":
            m.setdefault((c, b), {}).setdefault("diag med", {})[r] = d["lat_ms_med"]
            m[(c, b)].setdefault("diag p90", {})[r] = d["lat_ms_p90"]
        elif t == "mcp get_telemetry_snapshot":
            m.setdefault((c, b), {}).setdefault("snap med", {})[r] = d["lat_ms_med"]
        elif t == "mcp process":
            m.setdefault((c, b), {}).setdefault("cpu ms (60 calls)", {})[r] = d["cpu_ms_total"]
for k in sorted(m):
    for t, v in m[k].items():
        vals = [v[r] for r in sorted(v)]
        print(f"core{k[0]} {k[1]:8} {t:18} r1..r3 {vals} mean {st.mean(vals):.2f}")
