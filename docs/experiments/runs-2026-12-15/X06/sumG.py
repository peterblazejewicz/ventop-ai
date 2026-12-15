import json,glob,statistics as st
import sys
ROUNDS=[int(x) for x in sys.argv[1:]] or [1,2]
print("STREAM ms/tick (x06base / x06) per round")
rows={}
for b in ("x06base","x06"):
    for r in ROUNDS:
        for l in open(f"G_stream_{b}_r{r}.jsonl"):
            d=json.loads(l)
            if d["test"].startswith("stream"):
                rows.setdefault(d["test"],{}).setdefault(b,[]).append((d["cpu_ms_per_tick"],d["cpu_pct_one_core"],d["rss_fd_tick5"][1],d["gap_ms_max"]))
for t,v in rows.items():
    print(t)
    for b in v: print(" ",b,[x[0] for x in v[b]],"mean",round(st.mean(x[0] for x in v[b]),2),"pct",[x[1] for x in v[b]],"fds",[x[2] for x in v[b]],"gapmax",[x[3] for x in v[b]])
print("MCP30 core2")
m={}
for b in ("x06base","x06"):
    for r in ROUNDS:
        for l in open(f"G_mcp30_core2_{b}_r{r}.jsonl"):
            d=json.loads(l)
            t=d["test"]
            m.setdefault(t,{}).setdefault(b,[]).append(d.get("lat_ms_med",d.get("cpu_ms_total")) if t!="mcp process" else (d["cpu_ms_total"],d["maxrss_kb"]))
            if "lat_ms_p90" in d: m.setdefault(t+" p90",{}).setdefault(b,[]).append(d["lat_ms_p90"])
for t,v in m.items():
    print(t,{b:(x,round(st.mean(y if not isinstance(y,tuple) else y[0] for y in x),2)) for b,x in v.items()})
