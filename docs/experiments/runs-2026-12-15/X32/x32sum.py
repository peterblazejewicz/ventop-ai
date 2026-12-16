"""Summarise X32 pinned profiles: s1 / s1x30 / x32 per core and round.

Usage: x32sum.py <dir> [first_seq]  (dump windows with seq >= first_seq, default 1).
Per section: CPU us per tick (amortised), n per tick, us per occurrence.
Process CPU per tick: mean, median, and mean without the 15 s proc_sweep (phase noise)."""
import glob
import json
import os
import statistics as st
import sys

d = sys.argv[1]
first = int(sys.argv[2]) if len(sys.argv) > 2 else 1
P = "tick/collect/proc.refresh/proc.prefilter"
SECS = {
    "proc.*": ["tick/collect/proc.refresh", "tick/collect/proc.tracked"],
    "prefilter": [P],
    "recheck": [P + "/proc.recheck"],
    "lastpid": [P + "/proc.lastpid"],
    "list.full": [P + "/proc.list.full"],
    "list.partial": [P + "/proc.list.partial"],
    "list.skip": [P + "/proc.list.skip"],
    "read": ["tick/collect/proc.refresh/proc.read"],
    "threads": ["tick/collect/proc.tracked/proc.threads"],
}
BUILDS = ["s1", "s1x30", "x32"]


def load(f):
    out = []
    for line in open(f, errors="replace"):
        if line.startswith('{"edgetop_prof"'):
            x = json.loads(line)
            if x.get("ticks", 0) > 0 and x["seq"] >= first:
                out.append(x)
    return out


def sweep(x):
    return [(v["cpu_us"], v["n"]) for k, v in x["sections"].items() if k.endswith("/proc_sweep")]


def summ(dumps):
    t = sum(x["ticks"] for x in dumps)
    res = {
        "ticks": t,
        "cpu": sum(x["proc_cpu_us"] for x in dumps) / t,
        "med": st.median(x["proc_cpu_us"] / x["ticks"] for x in dumps),
        "exsweep": sum(x["proc_cpu_us"] - sum(c for c, _ in sweep(x)) for x in dumps) / t,
        "sweeps": sum(n for x in dumps for _, n in sweep(x)),
        "rc_med": st.median(x["sections"].get(P + "/proc.recheck", {}).get("cpu_us", 0) for x in dumps),
    }
    for k, paths in SECS.items():
        cpu = sum(x["sections"].get(p, {}).get("cpu_us", 0) for x in dumps for p in paths)
        n = sum(x["sections"].get(paths[0], {}).get("n", 0) for x in dumps)
        res[k] = (cpu / t, n / t, cpu / n if n else 0.0, n)
    return res


rows = {}
for f in sorted(glob.glob(os.path.join(d, "pin_c*_r*_*.prof"))):
    c, r, b = os.path.basename(f)[4:-5].split("_", 2)
    dumps = load(f)
    if dumps:
        rows[(c, r, b)] = summ(dumps)

print(f"Windows seq >= {first}. Section columns: us/tick amortised, n/tick, us/occurrence")
hdr = f"{'cpu':3} {'rnd':3} {'build':6} {'ticks':>5} {'CPU/tick':>8} {'median':>7} {'ex-sweep':>8} {'sweeps':>6} {'rc_med':>6}"
print(hdr + " | " + " | ".join(f"{k:>21}" for k in SECS))
for (c, r, b), s in sorted(rows.items(), key=lambda kv: (kv[0][0], kv[0][1], BUILDS.index(kv[0][2]))):
    line = f"{c:3} {r:3} {b:6} {s['ticks']:5} {s['cpu']:8.0f} {s['med']:7.0f} {s['exsweep']:8.0f} {s['sweeps']:6} {s['rc_med']:6.0f}"
    print(line + " | " + " | ".join(f"{s[k][0]:7.0f} {s[k][1]:5.2f} {s[k][2]:6.0f}" for k in SECS))

print("\nListing calls (full / partial / skip)")
for (c, r, b), s in sorted(rows.items()):
    if b != "s1":
        print(f"  {c} {r} {b:6}: full {s['list.full'][3]:3}  partial {s['list.partial'][3]:3}  skip {s['list.skip'][3]:3}  of {s['ticks']}")


def delta(a, bb):
    print(f"\nDelta {bb} - {a} per round (us/tick)")
    for c in sorted({k[0] for k in rows}):
        for r in sorted({k[1] for k in rows}):
            x, y = rows.get((c, r, a)), rows.get((c, r, bb))
            if x and y:
                print(
                    f"  {c} {r}: proc.* {y['proc.*'][0] - x['proc.*'][0]:7.0f}  prefilter {y['prefilter'][0] - x['prefilter'][0]:7.0f}"
                    f"  recheck {y['recheck'][0] - x['recheck'][0]:7.0f} (median {y['rc_med'] - x['rc_med']:5.0f})"
                    f"  | process mean {y['cpu'] - x['cpu']:7.0f}  median {y['med'] - x['med']:7.0f}  ex-sweep {y['exsweep'] - x['exsweep']:7.0f}"
                    f"  (sweeps {x['sweeps']}->{y['sweeps']})"
                )


delta("s1", "s1x30")
delta("s1x30", "x32")
delta("s1", "x32")
