import glob, json, re, os, statistics as st
for f in sorted(glob.glob("C_r*_core*_*_*.ndjson")):
    rows=[json.loads(l) for l in open(f) if l.startswith('{"edgetop_prof"')][1:]
    n=c=0
    for r in rows:
        for p,v in r["sections"].items():
            if p.endswith("proc_sweep"): n+=v["n"]; c+=v["cpu_us"]
    t=sum(r["ticks"] for r in rows); pt=[r["proc_cpu_us"]/r["ticks"] for r in rows]
    print(f"{f[2:-7]:28} ticks {t} sweeps {n} sweepcpu/tick {c/t:6.0f}  proc mean {st.mean(pt):6.0f} ex-sweep {st.mean(pt)-c/t:6.0f} median {st.median(pt):6.0f}")
