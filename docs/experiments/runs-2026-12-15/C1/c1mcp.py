import json, glob, statistics as st
print("pinned MCP, 30 calls, per round: x02 -> s1")
for core in (2,5):
    for key, name in (("mcp get_ai_diagnostics","diag med"),("mcp get_telemetry_snapshot","snap med"),("mcp process","CPU ms/60 calls")):
        out={}
        for b in ("x02","s1"):
            for r in (1,2):
                for l in open(f"M_mcp30_core{core}_{b}_r{r}.jsonl"):
                    d=json.loads(l)
                    if d["test"]==key:
                        out.setdefault(b,[]).append(d.get("lat_ms_med", d.get("cpu_ms_total")))
                        if key.endswith("diagnostics"): out.setdefault(b+"_p90",[]).append(d["lat_ms_p90"])
        print(f"cpu{core} {name:16}", {k:(v, round(st.mean(v),2)) for k,v in out.items()})
