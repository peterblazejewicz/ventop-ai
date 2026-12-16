import json, statistics as st
def load(f):
    return [json.loads(l) for l in open(f) if l.startswith("{")]
tests=None
print("BENCH (ventuno-two, --quick, hook off): s2 / b0 / 051 per pass p1 p2")
for lab in ("s2","b0","051"):
    for p in (1,2):
        rows=load(f"B_p{p}_{lab}.jsonl")
        print(lab,p)
        for r in rows:
            t=r.get("test")
            if t is None: continue
            keys={k:v for k,v in r.items() if k in("wall_ms_med","cpu_ms_med","cpu_ms_per_tick","cpu_pct_one_core","rss_fd_tick5","rss_fd_5s","maxrss_kb","gap_ms_max","lat_ms_med","lat_ms_p90","cpu_ms_total","tty_bytes_per_s")}
            print("  ",t,keys)
print("MCP pinned")
for core in (2,5):
    for key,name in (("mcp get_ai_diagnostics","diag"),("mcp get_telemetry_snapshot","snap"),("mcp process","proc")):
        res={}
        for b in("s1","s2"):
            for r in (1,2,3):
                for d in load(f"M_mcp30_core{core}_{b}_r{r}.jsonl"):
                    if d["test"]==key:
                        res.setdefault(b,[]).append((d.get("lat_ms_med",d.get("cpu_ms_total")), d.get("lat_ms_p90")))
        print(f"cpu{core} {name}", {b:[v[0] for v in vs] for b,vs in res.items()}, {b:round(st.mean(v[0] for v in vs),3) for b,vs in res.items()}, "p90",{b:[v[1] for v in vs] for b,vs in res.items()} if name=="diag" else "")
