#!/usr/bin/env python3
"""X31 summary: s1 vs x31 pinned profile, sysinfo + cpu.stat. usage: x31sum.py <dir>"""
import glob, json, os, re, statistics as st, sys
from collections import defaultdict
D = sys.argv[1]; BASE, CAND = "s1", "x31"
TARGET = ("tick/collect/sysinfo", "tick/collect/cpu.stat")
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
for f in sorted(glob.glob(os.path.join(D, "C_r*_core*_*.ndjson"))):
    m = re.match(r"C_r(\d+)_core(\d+)_(\S+)\.ndjson", os.path.basename(f))
    res[(m[1], m[2], m[3])] = load(f)
NEED = {"2": 250, "5": 750}
med_down = 0; pairs = 0
for core in ("2", "5"):
    print(f"== cpu{core}: per tick (us), {BASE} -> {CAND}")
    passes = 0; rounds = 0
    for r in sorted({k[0] for k in res}):
        if (r, core, BASE) not in res or (r, core, CAND) not in res: continue
        rounds += 1
        line = [f"  r{r}:"]
        tot = {}
        for b in (BASE, CAND):
            t, s, p = res[(r, core, b)]
            parts = []
            tot[b] = 0
            for sec in TARGET:
                n, cpu = s.get(sec, [0, 0])
                tot[b] += cpu / t
                parts.append(f"{sec.split('/')[-1]} n/tick {n/t:.2f} per-occ {cpu/max(n,1):.0f} amort {cpu/t:.0f}")
            line.append(f"\n     {b:4} ticks {t}: " + "; ".join(parts) + f"; sum {tot[b]:.0f}; proc CPU mean {st.mean(p):.0f} median {st.median(p):.0f}")
        d = tot[CAND] - tot[BASE]; ok = -d >= NEED[core]; passes += ok
        pb = res[(r, core, BASE)][2]; pc = res[(r, core, CAND)][2]
        dmed = st.median(pc) - st.median(pb); pairs += 1; med_down += dmed < 0
        line.append(f"\n     sum delta {d:+.0f} (need <= -{NEED[core]}: {'PASS' if ok else 'fail'}); proc CPU delta mean {st.mean(pc)-st.mean(pb):+.0f} median {dmed:+.0f}")
        print("".join(line))
    print(f"  target rule: {passes} of {rounds} rounds")
print(f"median process CPU down in {med_down} of {pairs} pairs (need 5 of 6)")
# other sections: biggest deltas across all rounds
for core in ("2", "5"):
    agg = {}
    for b in (BASE, CAND):
        T = 0; S = defaultdict(lambda: [0, 0])
        for (r, c, bb), (t, s, p) in res.items():
            if c == core and bb == b:
                T += t
                for k, v in s.items(): S[k][0] += v[0]; S[k][1] += v[1]
        agg[b] = (T, S)
    (tb, sb), (tc, sc) = agg[BASE], agg[CAND]
    print(f"== cpu{core} sections, all rounds, amortised us/tick (|delta| >= 30 or target)")
    for k in sorted(set(sb) | set(sc), key=lambda k: -(sb[k][1] / tb if k in sb else 0)):
        ab = sb[k][1] / tb if k in sb else 0; ac = sc[k][1] / tc if k in sc else 0
        if abs(ac - ab) >= 30 or k in TARGET:
            print(f"    {k:40} {BASE} {ab:7.0f} (n {sb[k][0] if k in sb else 0:4}) | {CAND} {ac:7.0f} (n {sc[k][0] if k in sc else 0:4}) | {ac-ab:+6.0f}")
