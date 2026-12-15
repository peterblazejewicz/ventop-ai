import json,sys,statistics as st
f=sys.argv[1]; sk=int(sys.argv[2]) if len(sys.argv)>2 else 1
D=[json.loads(l) for l in open(f) if l.startswith('{"edgetop_prof"')][sk:]
paths=sorted({p for d in D for p in d["sections"]})
print(f,len(D),"windows")
for p in paths:
    occ=[(d["sections"][p]["cpu_us"],d["sections"][p]["wall_us"],d["sections"][p]["n"]) for d in D if p in d["sections"]]
    ticks=sum(d["ticks"] for d in D); runs=sum(o[2] for o in occ)
    big=[o for o in occ if o[0]>=300 or o[1]>=3000]
    if p.split("/")[-1] in ("gpu.rescan","proc_sweep","npu.rescan","thermals","power_fan","run_facts","hwmon") or (len(occ)<len(D)*0.9):
        c=[o[0] for o in occ]; w=[o[1] for o in occ]
        print(f"{p:36} windows_with={len(occ):3}/{len(D)} cpu/occ med {st.median(c):6.0f} max {max(c):6.0f} wall/occ med {st.median(w):6.0f} max {max(w):6.0f} amort_cpu {sum(c)/ticks:6.0f} amort_wall {sum(w)/ticks:6.0f}")
# thermals / power_fan bimodality
for p in ("tick/collect/thermals","tick/collect/power_fan","mcp.request/mcp.get_ai_diagnostics/collect/thermals","mcp.request/mcp.get_ai_diagnostics/collect/power_fan"):
    if p in paths:
        w=[d["sections"].get(p,{"wall_us":0})["wall_us"] for d in D]; c=[d["sections"].get(p,{"cpu_us":0})["cpu_us"] for d in D]
        print(p,"wall sorted:",sorted(w)[::6],"cpu sorted:",sorted(c)[::6])
