#!/usr/bin/env python3
"""C1 summary: x02 vs s1 pinned profile. usage: c1sum.py <dir>"""
import glob, json, os, re, statistics as st, sys
from collections import defaultdict
D = sys.argv[1]; BASE, CAND = "x02", "s1"
def load(f):
    rows = [json.loads(l) for l in open(f) if l.startswith('{"edgetop_prof"')][1:]
    ticks = sum(r["ticks"] for r in rows)
    sec = defaultdict(lambda: [0, 0])
    for r in rows:
        for p, v in r["sections"].items():
            sec[p][0] += v["n"]; sec[p][1] += v["cpu_us"]
    pt = [r["proc_cpu_us"] / r["ticks"] for r in rows if r["ticks"]]
    return ticks, sec, pt
res = {}
for f in sorted(glob.glob(os.path.join(D, "C_r*_core*_*_*.ndjson"))):
    m = re.match(r"C_r(\d+)_core(\d+)_(plain|proc)_(\S+)\.ndjson", os.path.basename(f))
    res[(m[1], m[2], m[3], m[4])] = load(f)
EXP = {("2","plain"): (1.1, ), ("2","proc"): (2.8,), ("5","plain"): (4.9,), ("5","proc"): (12.8,)}
for core in ("2", "5"):
    for mode in ("plain", "proc"):
        print(f"== cpu{core} {mode}: process CPU per tick us (mean / median), x02 -> s1")
        deltas = []; agg = {BASE: [0, defaultdict(lambda: [0, 0])], CAND: [0, defaultdict(lambda: [0, 0])]}
        for r in sorted({k[0] for k in res}):
            if (r, core, mode, BASE) not in res or (r, core, mode, CAND) not in res: continue
            tb, sb, pb = res[(r, core, mode, BASE)]; tc, sc, pc = res[(r, core, mode, CAND)]
            d = st.mean(pc) - st.mean(pb); deltas.append(d)
            print(f"  r{r}: {st.mean(pb):.0f} / {st.median(pb):.0f} -> {st.mean(pc):.0f} / {st.median(pc):.0f}  delta mean {d:+.0f} median {st.median(pc)-st.median(pb):+.0f}  (ticks {tb}/{tc}; sweeps {sb['proc_sweep'][0]}/{sc['proc_sweep'][0]})")
            for b, (t, s) in ((BASE, (tb, sb)), (CAND, (tc, sc))):
                agg[b][0] += t
                for p, v in s.items(): agg[b][1][p][0] += v[0]; agg[b][1][p][1] += v[1]
        mean_d = st.mean(deltas); exp = EXP[(core, mode)][0] * 1000
        print(f"  mean delta {mean_d:+.0f} us (expected {-exp:.0f}; {(-mean_d / exp * 100):.0f} % of expectation, pass >= 70 %)")
        if core == "2" or True:
            tb, sb = agg[BASE]; tc, sc = agg[CAND]
            rows = []
            for p in set(sb) | set(sc):
                ab = sb[p][1] / tb if p in sb else 0; ac = sc[p][1] / tc if p in sc else 0
                rows.append((p, sb[p][0] if p in sb else 0, ab, sc[p][0] if p in sc else 0, ac))
            print(f"  sections (all rounds, amortised us/tick, n) -- s1 >= 250 us:")
            for p, nb, ab, nc, ac in sorted(rows, key=lambda x: -x[4]):
                if ac >= 250: print(f"    {p:50} x02 {ab:7.0f} (n {nb:4}) | s1 {ac:7.0f} (n {nc:4}) | {ac-ab:+7.0f}")
            print(f"  biggest deltas (|d| >= 100):")
            for p, nb, ab, nc, ac in sorted(rows, key=lambda x: -abs(x[4]-x[2])):
                if abs(ac-ab) >= 100: print(f"    {p:50} x02 {ab:7.0f} (n {nb:4}) | s1 {ac:7.0f} (n {nc:4}) | {ac-ab:+7.0f}")
