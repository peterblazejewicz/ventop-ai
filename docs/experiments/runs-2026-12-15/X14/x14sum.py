#!/usr/bin/env python3
"""X14 cost summary per run (one prof window per tick, EDGETOP_PROF_EVERY=1, first window skipped):
gpu.fdinfo n, per-occurrence mean, amortised us per tick, the split of its occurrences into reads
(>= 50 us) and skips (< 50 us, all clients idle and not due); gpu.rescan and proc_sweep counts
(phase check); process CPU per tick mean and median. usage: x14sum.py <dir> [base] [cand]"""
import glob, json, os, re, statistics as st, sys
D = sys.argv[1]; BASE = sys.argv[2] if len(sys.argv) > 2 else "s2"; CAND = sys.argv[3] if len(sys.argv) > 3 else "x14"
def load(f):
    rows = [json.loads(l) for l in open(f) if l.startswith('{"edgetop_prof"')][1:]
    ticks = sum(r["ticks"] for r in rows); sec = {}; fd = []
    for r in rows:
        for p, v in r["sections"].items():
            k = p.split("/")[-1]
            n, c = sec.get(k, (0, 0)); sec[k] = (n + v["n"], c + v["cpu_us"])
            if k == "gpu.fdinfo": fd.append(v["cpu_us"] / v["n"])
    pt = [r["proc_cpu_us"] / r["ticks"] for r in rows if r["ticks"]]
    return ticks, sec, pt, fd
res = {}
for f in sorted(glob.glob(os.path.join(D, "C_r*_core*_*.ndjson"))):
    m = re.match(r"C_r(\d+)_core(\d+)_(\S+)\.ndjson", os.path.basename(f))
    t = load(f)
    if t[0]: res[(m[1], m[2], m[3])] = t
for core in ("2", "5"):
    print(f"== cpu{core}")
    tot = {}
    for r in sorted({k[0] for k in res}):
        line = {}
        for b in (BASE, CAND):
            if (r, core, b) not in res: continue
            ticks, sec, pt, fd = res[(r, core, b)]
            n, c = sec.get("gpu.fdinfo", (0, 0))
            reads = [x for x in fd if x >= 50]; skips = [x for x in fd if x < 50]
            g = sec.get("gpu", (0, 0)); rs = sec.get("gpu.rescan", (0, 0)); sw = sec.get("proc_sweep", (0, 0))
            line[b] = (c / ticks, st.mean(pt), st.median(pt))
            a = tot.setdefault(b, [0, 0, []]); a[0] += ticks; a[1] += c; a[2] += pt
            print(f"r{r} {b:4} ticks {ticks} | gpu.fdinfo n {n} per-occ {c / n:.0f} amort {c / ticks:.0f} us/tick"
                  f" | reads {len(reads)} mean {st.mean(reads) if reads else 0:.0f} median {st.median(reads) if reads else 0:.0f}"
                  f" | skips {len(skips)} mean {st.mean(skips) if skips else 0:.1f}"
                  f" | gpu {g[1] / ticks:.0f} | gpu.rescan n {rs[0]} | proc_sweep n {sw[0]}"
                  f" | proc CPU/tick mean {st.mean(pt):.0f} median {st.median(pt):.0f}")
        if BASE in line and CAND in line:
            a, b_ = line[BASE], line[CAND]
            print(f"   delta r{r} cpu{core}: gpu.fdinfo amort {b_[0] - a[0]:+.0f} us/tick | proc CPU mean {b_[1] - a[1]:+.0f} median {b_[2] - a[2]:+.0f}")
    if tot:
        print(f"   {len(tot.get(BASE, [0, 0, []])[2])} windows: " + " | ".join(
            f"{b} gpu.fdinfo amort {v[1] / v[0]:.0f} us/tick, proc CPU/tick mean {st.mean(v[2]):.0f} median {st.median(v[2]):.0f}"
            for b, v in tot.items()))
