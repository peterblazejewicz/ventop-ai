#!/usr/bin/env python3
"""X34 summary (one prof window per tick, EDGETOP_PROF_EVERY=1, first window skipped for counts).
Per run: occurrence count n, per-occurrence CPU and amortised CPU per tick of the refresh sections
(thermals.read, npu.rescan, gpu.rescan, action_brain.read, action_brain.can_relist, storage.statvfs,
network.link, proc_sweep), process CPU per tick mean / median, and the age of the thermals value at
each emit: wall time from the end of the last thermals.read to the emit (the wall of the sections
after thermals plus events and emit in the read window, plus the wall_us of each later window; a
window ends at its emit; the first window counts as a read). Refresh intervals = wall time between consecutive reads.
usage: x34sum.py <dir> [base] [cand]  (X34t: x34sum.py . x34tbase x34t)
NVMe cost copy 2026-12-17 (costsum.py <dir> s6 nvme): storage sub-sections first.
Slice 6 copy (costsum6.py <dir> s6 nvme6): adds storage.nvme_first and the tick wall (tick section
wall_us) p50 / p90 / max and the storage section wall per tick, per core and build.
S6A copy (s6asum.py . s5 s6 / . s4 s5): builds without the d950018 leaf sections (s4, s5) have no
thermals.read, so their age / gap fields print n/a; per-round deltas also list the parent sections."""
import glob, json, os, re, statistics as st, sys

D = sys.argv[1]
BASE = sys.argv[2] if len(sys.argv) > 2 else "x34base"
CAND = sys.argv[3] if len(sys.argv) > 3 else "x34"
SECS = ["storage.statvfs", "storage.mounts", "storage.nvme_first", "storage.nvme_slow", "thermals.read", "gpu.rescan", "proc_sweep"]
# Wall of the collect after `thermals` (stream.rs order) plus events and emit: the time from the
# end of a thermals read to its emit in the same tick.
AFTER_THERMALS = ["npu", "action_brain", "storage", "network", "diagnostics", "run_facts"]
PARENTS = ["thermals", "npu", "gpu", "action_brain", "storage", "network", "power_fan"]


def load(f):
    rows = [json.loads(l) for l in open(f) if l.startswith('{"edgetop_prof"')]
    per = []  # per window: (wall_us, proc_cpu_us, ticks, {leaf: (n, cpu)})
    for r in rows:
        sec = {}
        for p, v in r["sections"].items():
            k = p.split("/")[-1]
            n, c = sec.get(k, (0, 0))
            sec[k] = (n + v["n"], c + v["cpu_us"])
        after = sum(r["sections"].get("tick/collect/" + k, {}).get("wall_us", 0) for k in AFTER_THERMALS)
        after += sum(r["sections"].get("tick/" + k, {}).get("wall_us", 0) for k in ("events", "emit"))
        # A thermals.read with >= 10 ms wall re-read the 8 slow PMIC zones (5 s rule, X28 row).
        burst = any(p.endswith("/thermals.read") and v["wall_us"] >= 10000 for p, v in r["sections"].items())
        sec["slow_burst"] = (int(burst), 0)
        per.append((r["wall_us"], r["proc_cpu_us"], r["ticks"], sec, after, r["sections"]["tick"]["wall_us"],
                    r["sections"].get("tick/collect/storage", {}).get("wall_us", 0)))
    return per


def ages(per, name="thermals.read"):
    """Age (ms) of the value at each emit after window 0, and intervals between reads (ms)."""
    since = 0.0  # wall from the last read to the emit of the current window (window ends at its emit)
    out, gaps, acc = [], [], None
    for i, (wall, _, _, sec, after, _, _) in enumerate(per):
        read = sec.get(name, (0, 0))[0] > 0
        if i == 0:
            acc = 0.0
            since = after / 1000
            continue
        since += wall / 1000
        acc += wall / 1000
        if read:
            gaps.append(acc)
            acc = 0.0
            since = after / 1000
        out.append(since)
    return out, gaps


def summarize(per):
    w = per[1:]
    ticks = sum(x[2] for x in w)
    tot = {}
    for _, _, _, sec, _, _, _ in w:
        for k, (n, c) in sec.items():
            a = tot.setdefault(k, [0, 0])
            a[0] += n
            a[1] += c
    pt = [x[1] / x[2] for x in w if x[2]]
    sweep = [sec.get("proc_sweep", (0, 0))[1] for _, _, _, sec, _, _, _ in w]
    pt_ns = [(x[1] - s) / x[2] for x, s in zip(w, sweep) if x[2]]
    return ticks, tot, pt, pt_ns


def fmt_sec(tot, ticks, k):
    n, c = tot.get(k, (0, 0))
    return f"{k} n {n} occ {c / n if n else 0:.0f} amort {c / ticks:.0f}"


res = {}
for f in sorted(glob.glob(os.path.join(D, "C_r*_core*_*.ndjson"))):
    m = re.match(r"C_r(\d+)_core(\d+)_(\S+)\.ndjson", os.path.basename(f))
    per = load(f)
    if len(per) > 1:
        res[(m[1], m[2], m[3])] = per

print("Stream 1000, pinned, hook on. us CPU; amort = per tick over the measured windows.")
for core in ("2", "5"):
    print(f"\n== cpu{core}")
    agg = {}
    for r in sorted({k[0] for k in res}):
        line = {}
        for b in (BASE, CAND):
            if (r, core, b) not in res:
                continue
            per = res[(r, core, b)]
            ticks, tot, pt, pt_ns = summarize(per)
            ag, gaps = ages(per)
            line[b] = (ticks, tot, pt, pt_ns)
            a = agg.setdefault(b, {"ticks": 0, "tot": {}, "pt": [], "pt_ns": [], "age": [], "gaps": []})
            a["ticks"] += ticks
            for k, (n, c) in tot.items():
                t = a["tot"].setdefault(k, [0, 0])
                t[0] += n
                t[1] += c
            a["pt"] += pt
            a["pt_ns"] += pt_ns
            a["age"] += ag
            a["gaps"] += gaps
            print(f"r{r} {b:8} ticks {ticks} | " + " | ".join(fmt_sec(tot, ticks, k) for k in SECS))
            print(f"   {'':8} parents amort: " + ", ".join(
                f"{k} {tot.get(k, (0, 0))[1] / ticks:.0f}" for k in PARENTS)
                  + f" | proc CPU/tick mean {st.mean(pt):.0f} median {st.median(pt):.0f}"
                  + f" | without proc_sweep mean {st.mean(pt_ns):.0f}"
                  + (f" | thermals age at emit max {max(ag):.0f} ms p50 {st.median(ag):.0f}"
                     f" | read gaps max {max(gaps):.0f} min {min(gaps):.0f} ms" if gaps else
                     " | thermals age n/a (no thermals.read leaf)"))
        if BASE in line and CAND in line:
            (tb, ob, pb, nb), (tc, oc, pc, nc) = line[BASE], line[CAND]
            d = []
            for k in SECS + PARENTS:
                d.append(f"{k} {oc.get(k, (0, 0))[1] / tc - ob.get(k, (0, 0))[1] / tb:+.0f}")
            print(f"   delta r{r} cpu{core} (cand - base, amort us/tick): " + ", ".join(d))
            print(f"   delta r{r} cpu{core}: proc CPU mean {st.mean(pc) - st.mean(pb):+.0f} median "
                  f"{st.median(pc) - st.median(pb):+.0f} | without proc_sweep mean {st.mean(nc) - st.mean(nb):+.0f}")
    print(f"-- cpu{core} all rounds")
    for b, a in agg.items():
        t = a["ticks"]
        print(f"{b:8} ticks {t} | " + " | ".join(fmt_sec(a["tot"], t, k) for k in SECS))
        tw, sw = [], []
        for rr in sorted({k[0] for k in res}):
            if (rr, core, b) in res:
                tw += [x[5] for x in res[(rr, core, b)][1:]]
                sw += [x[6] for x in res[(rr, core, b)][1:]]
        tw.sort()
        sw.sort()
        print(f"{'':8} storage wall ms p50 {st.median(sw) / 1000:.2f} p90 {sw[int(0.9 * len(sw))] / 1000:.2f}"
              f" max {sw[-1] / 1000:.2f} | ticks with storage >= 5 ms: {sum(t >= 5000 for t in sw)}")
        print(f"{'':8} tick wall ms p50 {st.median(tw) / 1000:.2f} p90 {tw[int(0.9 * len(tw))] / 1000:.2f}"
              f" p99 {tw[int(0.99 * len(tw))] / 1000:.2f} max {tw[-1] / 1000:.2f} | ticks >= 5 ms: {sum(t >= 5000 for t in tw)}")
        print(f"{'':8} proc CPU/tick mean {st.mean(a['pt']):.0f} median {st.median(a['pt']):.0f}"
              f" | without proc_sweep mean {st.mean(a['pt_ns']):.0f}"
              + (f" | thermals age max {max(a['age']):.0f} ms p50 {st.median(a['age']):.0f} p90 "
                 f"{sorted(a['age'])[int(0.9 * len(a['age']))]:.0f}" if a['gaps'] else " | thermals age n/a"))
    if BASE in agg and CAND in agg:
        B, C = agg[BASE], agg[CAND]
        sel = SECS + ["thermals", "npu", "gpu", "action_brain", "storage", "network"]
        print("delta all rounds (amort us/tick): " + ", ".join(
            f"{k} {C['tot'].get(k, (0, 0))[1] / C['ticks'] - B['tot'].get(k, (0, 0))[1] / B['ticks']:+.0f}"
            for k in sel))
        print(f"delta all rounds: proc CPU mean {st.mean(C['pt']) - st.mean(B['pt']):+.0f} median "
              f"{st.median(C['pt']) - st.median(B['pt']):+.0f} | without proc_sweep mean "
              f"{st.mean(C['pt_ns']) - st.mean(B['pt_ns']):+.0f}")

s200 = sorted(glob.glob(os.path.join(D, "S200_core*_*.ndjson")))
if s200:
    print("\nStream 200, cpu2, hook on")
    for f in s200:
        per = load(f)
        ticks, tot, pt, _ = summarize(per)
        wall_s = sum(x[0] for x in per[1:]) / 1e6
        print(os.path.basename(f))
        for k in ["thermals.read", "npu.rescan", "gpu.rescan", "action_brain.read", "storage.statvfs",
                  "network.link", "action_brain.can_relist"]:
            n = tot.get(k, (0, 0))[0]
            _, gaps = ages(per, k)
            g = f" gaps min {min(gaps):.0f} p50 {st.median(gaps):.0f} max {max(gaps):.0f} ms" if gaps else ""
            print(f"   {k} n {n} in {wall_s:.1f} s ({n / wall_s * 0.9:.2f} per 900 ms){g}")
        ag, _ = ages(per)
        print(f"   ticks {ticks}, proc CPU/tick mean {st.mean(pt):.0f} median {st.median(pt):.0f},"
              f" thermals age max {max(ag):.0f} ms p50 {st.median(ag):.0f}")
