"""Summarise X30 pinned profiles: per core and round, base vs cand.

Per section: CPU us per tick (amortised), occurrences per tick, CPU us per occurrence.
Process CPU per tick: mean, median, and mean without the 15 s proc_sweep (phase noise).
The first dump window (tick 0, first sight of all pids) is skipped."""
import glob
import json
import os
import statistics as st
import sys

d = sys.argv[1]
P = "tick/collect/proc.refresh/proc.prefilter"
SECS = {
    "prefilter": [P],
    "lastpid": [P + "/proc.lastpid"],
    "list.full": [P + "/proc.list.full"],
    "list.partial": [P + "/proc.list.partial"],
    "list.skip": [P + "/proc.list.skip"],
    "recheck": [P + "/proc.recheck"],
    "read": ["tick/collect/proc.refresh/proc.read"],
    "threads": ["tick/collect/proc.tracked/proc.threads"],
    "proc.*": ["tick/collect/proc.refresh", "tick/collect/proc.tracked"],
}


def load(f):
    out = []
    for line in open(f, errors="replace"):
        if line.startswith('{"edgetop_prof"'):
            x = json.loads(line)
            if x.get("ticks", 0) > 0:
                out.append(x)
    return out[1:]


def sweep_us(x):
    return sum(v["cpu_us"] for k, v in x["sections"].items() if k.endswith("/proc_sweep"))


def summ(dumps):
    t = sum(x["ticks"] for x in dumps)
    res = {
        "ticks": t,
        "cpu": sum(x["proc_cpu_us"] for x in dumps) / t,
        "med": st.median(x["proc_cpu_us"] / x["ticks"] for x in dumps),
        "exsweep": sum(x["proc_cpu_us"] - sweep_us(x) for x in dumps) / t,
        "sweeps": sum(
            v["n"] for x in dumps for k, v in x["sections"].items() if k.endswith("/proc_sweep")
        ),
    }
    for k, paths in SECS.items():
        cpu = sum(x["sections"].get(p, {}).get("cpu_us", 0) for x in dumps for p in paths)
        n = sum(x["sections"].get(paths[0], {}).get("n", 0) for x in dumps)
        res[k] = (cpu / t, n / t, cpu / n if n else 0.0, n)
    return res


rows = []
for f in sorted(glob.glob(os.path.join(d, "pin_c*_r*_*.prof"))):
    c, r, b = os.path.basename(f)[4:-5].split("_")
    rows.append((c, r, b, summ(load(f))))

print("Per run (first window skipped). Section columns: us/tick amortised, n/tick, us/occurrence")
hdr = f"{'cpu':3} {'rnd':3} {'build':5} {'ticks':>5} {'CPU/tick':>8} {'median':>7} {'ex-sweep':>8} {'sweeps':>6}"
print(hdr + " | " + " | ".join(f"{k:>21}" for k in SECS))
for c, r, b, s in rows:
    line = f"{c:3} {r:3} {b:5} {s['ticks']:5} {s['cpu']:8.0f} {s['med']:7.0f} {s['exsweep']:8.0f} {s['sweeps']:6}"
    print(line + " | " + " | ".join(f"{s[k][0]:7.0f} {s[k][1]:5.2f} {s[k][2]:6.0f}" for k in SECS))

print("\nListing calls per run (cand: full / partial / skip; base: one full listing per tick)")
for c, r, b, s in rows:
    if b == "cand":
        print(f"  {c} {r}: full {s['list.full'][3]:3}  partial {s['list.partial'][3]:3}  skip {s['list.skip'][3]:3}  of {s['ticks']} ticks")

print("\nDelta cand - base per round (us/tick)")
for c in sorted({x[0] for x in rows}):
    for r in sorted({x[1] for x in rows}):
        sb = [s for cc, rr, bb, s in rows if cc == c and rr == r and bb == "base"]
        sc = [s for cc, rr, bb, s in rows if cc == c and rr == r and bb == "cand"]
        if sb and sc:
            b0, c0 = sb[0], sc[0]
            print(
                f"  {c} {r}: proc.* {c0['proc.*'][0] - b0['proc.*'][0]:7.0f}  prefilter {c0['prefilter'][0] - b0['prefilter'][0]:7.0f}"
                f"  read {c0['read'][0] - b0['read'][0]:5.0f}  threads {c0['threads'][0] - b0['threads'][0]:6.0f}"
                f"  | process mean {c0['cpu'] - b0['cpu']:7.0f}  median {c0['med'] - b0['med']:7.0f}  ex-sweep {c0['exsweep'] - b0['exsweep']:7.0f}"
                f"  (sweeps {b0['sweeps']}->{c0['sweeps']})"
            )
