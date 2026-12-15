#!/usr/bin/env python3
"""X29 cost summary per run (one prof window per tick, EDGETOP_PROF_EVERY=1, first window skipped):
npu.rescan, gpu.rescan, proc_sweep: occurrences n, CPU per occurrence (mean), amortised us per tick;
the pending re-checks (npu/gpu.rescan.pending, inside the rescans); process CPU per tick mean and
median. usage: x29sum.py <dir> [base label] [cand label]"""
import glob, json, os, re, statistics as st, sys
D = sys.argv[1]; BASE = sys.argv[2] if len(sys.argv) > 2 else "x25fix"; CAND = sys.argv[3] if len(sys.argv) > 3 else "x29"
SECS = ["npu.rescan", "gpu.rescan", "proc_sweep", "npu.rescan.pending", "gpu.rescan.pending",
        "npu.rescan.walk", "gpu.rescan.walk"]
def load(f):
    rows = [json.loads(l) for l in open(f) if l.startswith('{"edgetop_prof"')][1:]
    ticks = sum(r["ticks"] for r in rows)
    out = {}
    for r in rows:
        for p, v in r["sections"].items():
            k = p.split("/")[-1]
            n, c = out.get(k, (0, 0)); out[k] = (n + v["n"], c + v["cpu_us"])
    per_tick = [r["proc_cpu_us"] / r["ticks"] for r in rows if r["ticks"]]
    return ticks, out, per_tick
res = {}
for f in sorted(glob.glob(os.path.join(D, "C_r*_core*_*.ndjson"))):
    m = re.match(r"C_r(\d+)_core(\d+)_(\S+)\.ndjson", os.path.basename(f))
    res[(m[1], m[2], m[3])] = load(f)
for core in ("2", "5"):
    print(f"== cpu{core}: per run  section n / per-occurrence us / amortised us per tick")
    tot = {BASE: [0, 0, {}], CAND: [0, 0, {}]}
    for r in sorted({k[0] for k in res}):
        for b in (BASE, CAND):
            if (r, core, b) not in res: continue
            ticks, sec, pt = res[(r, core, b)]
            cells = []
            for s in SECS:
                n, c = sec.get(s, (0, 0))
                cells.append(f"{s} {n}/{(c / n if n else 0):.0f}/{c / ticks:.0f}")
                a = tot[b][2].setdefault(s, [0, 0]); a[0] += n; a[1] += c
            tot[b][0] += ticks; tot[b][1] += sum(pt) * 1.0
            print(f"r{r} {b:7} ticks {ticks} proc CPU/tick mean {st.mean(pt):.0f} median {st.median(pt):.0f} | " + " | ".join(cells))
    print(f"-- cpu{core} 3-round totals (amortised us per tick, n)")
    for s in SECS + ["rescans (npu+gpu)"]:
        vals = []
        for b in (BASE, CAND):
            ticks = tot[b][0]
            if s.startswith("rescans"):
                c = sum(tot[b][2].get(x, [0, 0])[1] for x in ("npu.rescan", "gpu.rescan")); n = ""
            else:
                n, c = tot[b][2].get(s, [0, 0])
            vals.append((n, c / ticks if ticks else 0))
        print(f"   {s:20} {BASE} n {vals[0][0]} {vals[0][1]:.1f} | {CAND} n {vals[1][0]} {vals[1][1]:.1f} | delta {vals[1][1] - vals[0][1]:+.1f}")
