"""Summarise X05 pinned profiles: per core and round, base vs cand, proc.* sections.
Per section: mean CPU us per tick, occurrences per tick, CPU us per occurrence."""
import json, glob, os, sys, statistics as st
d = sys.argv[1]
SECS = {"proc.prefilter": ["tick/collect/proc.refresh/proc.prefilter"],
        "proc.sysinfo|read": ["tick/collect/proc.refresh/proc.sysinfo", "tick/collect/proc.refresh/proc.read"],
        "proc.threads": ["tick/collect/proc.tracked/proc.threads"],
        "proc.refresh+tracked": ["tick/collect/proc.refresh", "tick/collect/proc.tracked"]}
def load(f):
    out = []
    for line in open(f, errors="replace"):
        if line.startswith('{"edgetop_prof"'):
            x = json.loads(line)
            if x.get("ticks", 0) > 0: out.append(x)
    return out[1:]  # skip first window
def summ(dumps):
    t = sum(x["ticks"] for x in dumps)
    res = {"ticks": t, "proc_cpu": sum(x["proc_cpu_us"] for x in dumps) / t,
           "proc_cpu_med": st.median(x["proc_cpu_us"] / x["ticks"] for x in dumps)}
    for k, paths in SECS.items():
        cpu = sum(x["sections"].get(p, {}).get("cpu_us", 0) for x in dumps for p in paths)
        n = sum(x["sections"].get(p, {}).get("n", 0) for x in dumps for p in paths[:1] if k != "proc.sysinfo|read") if k != "proc.sysinfo|read" else sum(x["sections"].get(p, {}).get("n", 0) for x in dumps for p in paths)
        if k == "proc.refresh+tracked": n = sum(x["sections"].get(paths[0], {}).get("n", 0) for x in dumps)
        res[k] = (cpu / t, n / t, cpu / n if n else 0)
    return res
rows = []
for f in sorted(glob.glob(os.path.join(d, "pin_c*_r*_*.prof"))):
    c, r, b = os.path.basename(f)[4:-5].split("_")
    rows.append((c, r, b, summ(load(f))))
print(f"{'cpu':4} {'rnd':3} {'build':5} {'ticks':>5} {'proc CPU/tick':>13} {'median':>7} | " + " | ".join(f"{k} (us/tick, n/tick, us/occ)" for k in SECS))
agg = {}
for c, r, b, s in rows:
    print(f"{c:4} {r:3} {b:5} {s['ticks']:5} {s['proc_cpu']:13.0f} {s['proc_cpu_med']:7.0f} | " + " | ".join(f"{s[k][0]:7.0f} {s[k][1]:5.2f} {s[k][2]:7.0f}" for k in SECS))
    agg.setdefault((c, b), []).append(s)
print("\ndelta cand - base per round (us/tick): process CPU mean, proc.refresh+tracked")
for c in sorted({x[0] for x in rows}):
    for r in sorted({x[1] for x in rows}):
        sb = [s for cc, rr, bb, s in rows if cc == c and rr == r and bb == "base"]
        sc = [s for cc, rr, bb, s in rows if cc == c and rr == r and bb == "cand"]
        if sb and sc:
            print(f"  {c} {r}: process {sc[0]['proc_cpu'] - sb[0]['proc_cpu']:8.0f}   proc.* {sc[0]['proc.refresh+tracked'][0] - sb[0]['proc.refresh+tracked'][0]:8.0f}   prefilter {sc[0]['proc.prefilter'][0] - sb[0]['proc.prefilter'][0]:7.0f}   read {sc[0]['proc.sysinfo|read'][0] - sb[0]['proc.sysinfo|read'][0]:6.0f}   threads {sc[0]['proc.threads'][0] - sb[0]['proc.threads'][0]:7.0f}")
