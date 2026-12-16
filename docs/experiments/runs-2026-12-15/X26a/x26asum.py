"""X26a summary: fan sections per occurrence and amortised per tick, process CPU per tick,
fan state per run (from stdout and the cooling-device sampler), deltas base -> cand per round.

usage: x26asum.py <dir> [skip windows, default 1]
"""
import glob, json, os, re, statistics as st, sys

D = sys.argv[1]
SKIP = int(sys.argv[2]) if len(sys.argv) > 2 else 1
BASE, CAND = "x26abase", "x26a"
SECS = ["power_fan", "power.fan_fast", "power.fan_scan", "power.fan_input", "power.fan_fault"]


def load(f):
    rows = [json.loads(l) for l in open(f) if l.startswith('{"edgetop_prof"')][SKIP:]
    ticks = sum(r["ticks"] for r in rows)
    res = {"ticks": ticks, "proc_mean": sum(r["proc_cpu_us"] for r in rows) / ticks,
           "proc_med": st.median(r["proc_cpu_us"] / r["ticks"] for r in rows)}
    for s in SECS:
        n = cpu = wall = 0
        for r in rows:
            for p, v in r["sections"].items():
                if p.split("/")[-1] == s:
                    n += v["n"]; cpu += v["cpu_us"]; wall += v["wall_us"]
        res[s] = (n, cpu, wall)
    out = f[:-len(".ndjson")] + ".out"
    fans = []
    for l in open(out):
        try:
            s = json.loads(l)
        except Exception:
            continue
        fans.append((s.get("timestamp_unix_ms"), s["power_fan"].get("fan_rpm")))
    res["fans"] = fans
    cool = f[:-len(".ndjson")] + ".cool.txt"
    res["cool"] = [tuple(int(x) for x in l.split()) for l in open(cool)] if os.path.exists(cool) else []
    return res


runs = {}
for f in sorted(glob.glob(os.path.join(D, "C_r*_core*_*.ndjson"))):
    m = re.match(r"C_r(\d+)_core(\d+)_(\S+)\.ndjson", os.path.basename(f))
    runs[(int(m[1]), int(m[2]), m[3])] = load(f)


def po(x):
    return f"{x[0]:>3} {x[1] / x[0]:6.0f}" if x[0] else f"{0:>3} {'-':>6}"


def fan_amort(r):
    return (r["power.fan_fast"][1] + r["power.fan_scan"][1]) / r["ticks"]


print(f"skip {SKIP} windows; us CPU. per-occ = section CPU / n; /tick = section CPU / ticks")
print(f"{'r':>2} {'c':>1} {'bin':9} {'tk':>3} {'proc mean':>9} {'med':>6} | power_fan/tick | fast n per-occ |"
      f" scan n per-occ | fan amort/tick | input n | fan rpm min-max (ticks>0) | cool state>0 samples, max C")
for k in sorted(runs, key=lambda k: (k[1], k[0], k[2] != BASE)):
    r = runs[k]; t = r["ticks"]
    rpms = [x for _, x in r["fans"] if x is not None]
    nz = sum(1 for x in rpms if x > 0)
    cool_on = sum(1 for c in r["cool"] if c[1] > 0)
    tmax = max((c[2] for c in r["cool"]), default=0) / 1000
    print(f"{k[0]:>2} {k[1]} {k[2]:9} {t:>3} {r['proc_mean']:>9.0f} {r['proc_med']:>6.0f} |"
          f" {r['power_fan'][1] / t:>14.0f} | {po(r['power.fan_fast'])} | {po(r['power.fan_scan'])} |"
          f" {fan_amort(r):>14.0f} | {r['power.fan_input'][0]:>7} | {min(rpms)}-{max(rpms)} ({nz}) | {cool_on}, {tmax:.1f}")

print("\ndeltas cand - base per round (us/tick): fan amortised (fast+scan), power_fan, process CPU mean, median")
for c in (2, 5):
    fa, pm = [], []
    for rr in sorted({k[0] for k in runs}):
        b, x = runs.get((rr, c, BASE)), runs.get((rr, c, CAND))
        if not b or not x:
            continue
        d = (fan_amort(x) - fan_amort(b), x["power_fan"][1] / x["ticks"] - b["power_fan"][1] / b["ticks"],
             x["proc_mean"] - b["proc_mean"], x["proc_med"] - b["proc_med"])
        fa.append(d[0]); pm.append(d[2])
        print(f"cpu{c} r{rr}: fan {fan_amort(b):.0f} -> {fan_amort(x):.0f} ({d[0]:+.0f}); power_fan {d[1]:+.0f};"
              f" proc mean {b['proc_mean']:.0f} -> {x['proc_mean']:.0f} ({d[2]:+.0f}); median {b['proc_med']:.0f} -> {x['proc_med']:.0f} ({d[3]:+.0f})")
    if fa:
        print(f"cpu{c} mean: fan {st.mean(fa):+.0f}, proc mean {st.mean(pm):+.0f}")

print("\nfan start lag (first cooling state > 0 vs first tick with fan_rpm > 0), per run where it happened")
for k in sorted(runs, key=lambda k: (k[1], k[0], k[2] != BASE)):
    r = runs[k]
    on = next((c[0] for c in r["cool"] if c[1] > 0), None)
    prev_off = r["cool"] and r["cool"][0][1] == 0
    first_rpm = next((ts for ts, x in r["fans"] if x and x > 0), None)
    first_tick_rpm0 = r["fans"] and (r["fans"][0][1] or 0) == 0
    if on and prev_off:
        lag = (first_rpm - on) / 1000 if first_rpm else None
        print(f"r{k[0]} core{k[1]} {k[2]}: cooling on at +{(on - r['cool'][0][0]) / 1000:.1f} s of sampler,"
              f" first fan_rpm>0 {'never' if lag is None else f'{lag:+.1f} s after'}")
    elif first_tick_rpm0 and first_rpm:
        print(f"r{k[0]} core{k[1]} {k[2]}: fan_rpm>0 from {(first_rpm - r['fans'][0][0]) / 1000:.1f} s (cooling on before sampler)")
