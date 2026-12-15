"""X25 summary: unified /proc sweep count, spacing and cost; adoptions; walks after sweeps.

usage: x25sum.py <dir with C_r<r>_core<c>_<bin>.ndjson> [skip windows, default 1]

Per run (one prof window per tick, EDGETOP_PROF_EVERY=1):
- sweeps: proc_sweep occurrences in the measured windows (after skip), per-occurrence CPU;
- min gap: smallest tick distance between two proc_sweep ticks over the whole run (seq 0 incl.);
- adopt lag: for each gpu/npu.sweep_adopt, ticks since the latest proc_sweep (0 = same tick);
- first rescan after a sweep, per consumer: walked or skipped (x06 always walks after its own
  sweep; x25 carries the sweep's pre-walk last pid, so a skip is a walk avoided);
- walks: gpu.rescan.walk + npu.rescan.walk occurrences and amortised CPU per tick.
"""
import glob
import json
import os
import re
import statistics as st
import sys

D = sys.argv[1]
SKIP = int(sys.argv[2]) if len(sys.argv) > 2 else 1


def leafs(r):
    out = {}
    for p, v in r["sections"].items():
        k = p.split("/")[-1]
        n, c = out.get(k, (0, 0))
        out[k] = (n + v["n"], c + v["cpu_us"])
    return out


def load(f):
    allrows = [json.loads(l) for l in open(f) if l.startswith('{"edgetop_prof"')]
    rows = allrows[SKIP:]
    ticks = sum(r["ticks"] for r in rows)
    L = [leafs(r) for r in rows]
    tot = lambda k: (sum(x.get(k, (0, 0))[0] for x in L), sum(x.get(k, (0, 0))[1] for x in L))
    res = {"ticks": ticks,
           "proc_mean": sum(r["proc_cpu_us"] for r in rows) / ticks,
           "proc_med": st.median(r["proc_cpu_us"] / r["ticks"] for r in rows)}
    for k in ("proc_sweep", "gpu.sweep_adopt", "npu.sweep_adopt", "gpu.rescan", "npu.rescan",
              "gpu.rescan.walk", "npu.rescan.walk"):
        res[k] = tot(k)
    res["ex_sweep"] = (sum(r["proc_cpu_us"] for r in rows) - res["proc_sweep"][1]) / ticks
    # whole-run event sequence for gaps, adopt lag and first-rescan-after-sweep
    seqL = [(r["seq"], leafs(r)) for r in allrows]
    sweep_ticks = [s for s, x in seqL if "proc_sweep" in x]
    res["sweep_ticks"] = sweep_ticks
    gaps = [b - a for a, b in zip(sweep_ticks, sweep_ticks[1:])]
    res["min_gap"] = min(gaps) if gaps else None
    lags = []
    for s, x in seqL:
        for k in ("gpu.sweep_adopt", "npu.sweep_adopt"):
            if k in x:
                prev = [t for t in sweep_ticks if t <= s]
                lags.append(s - prev[-1] if prev else None)
    res["adopt_lags"] = lags
    first = {}
    for c in ("gpu", "npu"):
        walked = skipped = 0
        pending = False
        for s, x in seqL:
            if pending and f"{c}.rescan" in x:
                if f"{c}.rescan.walk" in x:
                    walked += 1
                else:
                    skipped += 1
                pending = False
            if "proc_sweep" in x or f"{c}.sweep_adopt" in x:
                pending = True
        first[c] = (walked, skipped)
    res["first"] = first
    return res


runs = {}
for f in sorted(glob.glob(os.path.join(D, "C_r*_core*_*.ndjson"))):
    m = re.match(r"C_r(\d+)_core(\d+)_(\S+)\.ndjson", os.path.basename(f))
    runs[(int(m[1]), int(m[2]), m[3])] = load(f)

print(f"skip {SKIP} windows; CPU in us; amort = section CPU / ticks")
print(f"{'r':>2} {'core':>4} {'bin':4} {'ticks':>5} {'proc mean':>9} {'med':>6} {'ex-sweep':>8} | "
      f"{'sweeps':>6} {'per-occ':>7} {'amort':>5} | sweep ticks (whole run) | min gap | "
      f"adopt g/n (lag ticks) | 1st rescan after sweep walked/skipped gpu, npu | "
      f"walks g+n n, amort")
for k in sorted(runs, key=lambda k: (k[1], k[0], k[2])):
    r = runs[k]
    n, c = r["proc_sweep"]
    wn = r["gpu.rescan.walk"][0] + r["npu.rescan.walk"][0]
    wc = (r["gpu.rescan.walk"][1] + r["npu.rescan.walk"][1]) / r["ticks"]
    fg, fn = r["first"]["gpu"], r["first"]["npu"]
    print(f"{k[0]:>2} {k[1]:>4} {k[2]:4} {r['ticks']:>5} {r['proc_mean']:>9.0f} {r['proc_med']:>6.0f} "
          f"{r['ex_sweep']:>8.0f} | {n:>6} {c / n if n else 0:>7.0f} {c / r['ticks']:>5.0f} | "
          f"{','.join(map(str, r['sweep_ticks']))} | {r['min_gap']} | "
          f"{r['gpu.sweep_adopt'][0]}/{r['npu.sweep_adopt'][0]} ({','.join(map(str, r['adopt_lags']))}) | "
          f"{fg[0]}/{fg[1]}, {fn[0]}/{fn[1]} | {wn}, {wc:.0f}")

print("\nDelta x25 - x06 per round and core (us per tick)")
for core in sorted({k[1] for k in runs}):
    for rnd in sorted({k[0] for k in runs}):
        b, c = runs.get((rnd, core, "x06")), runs.get((rnd, core, "x25"))
        if not (b and c):
            continue
        print(f"core{core} r{rnd}: sweeps {b['proc_sweep'][0]} -> {c['proc_sweep'][0]}; "
              f"process CPU/tick {b['proc_mean']:.0f} -> {c['proc_mean']:.0f} "
              f"({c['proc_mean'] - b['proc_mean']:+.0f}), median {b['proc_med']:.0f} -> "
              f"{c['proc_med']:.0f}; ex proc_sweep {b['ex_sweep']:.0f} -> {c['ex_sweep']:.0f} "
              f"({c['ex_sweep'] - b['ex_sweep']:+.0f})")
