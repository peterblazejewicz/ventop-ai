"""X26 summary: power sub-sections per occurrence and per tick, process CPU per tick, values.

usage: x26sum.py <dir with C_r<r>_core<c>_<bin>.ndjson (+ .out)> [skip windows, default 1]
Per-occurrence = section CPU (or wall) / section count; per tick = section CPU / ticks.
'fan read' = fan_fast + fan_scan occurrences (a fast read that falls back to a scan counts twice).
"""
import glob, json, os, re, statistics as st, sys

D = sys.argv[1]
SKIP = int(sys.argv[2]) if len(sys.argv) > 2 else 1
SECS = ["power_fan", "power.fan_fast", "power.fan_scan", "power.fan_input", "power.fan_fault",
        "power.ina_power", "power.ina_volt", "power.ina_curr", "power.plan"]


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
    # fan_input split by parent (fast path vs scan)
    for par in ("power.fan_fast", "power.fan_scan"):
        n = cpu = 0
        for r in rows:
            for p, v in r["sections"].items():
                if p.endswith(par + "/power.fan_input"):
                    n += v["n"]; cpu += v["cpu_us"]
        res["input@" + par] = (n, cpu)
    out = f[:-len(".ndjson")] + ".out"
    vals = {"fan": [], "p": [], "v": [], "i": []}
    if os.path.exists(out):
        for l in open(out):
            try:
                pf = json.loads(l)["power_fan"]
            except Exception:
                continue
            vals["fan"].append(pf.get("fan_rpm")); vals["p"].append(pf.get("board_power_watts"))
            vals["v"].append(pf.get("board_voltage_v")); vals["i"].append(pf.get("board_current_a"))
    res["vals"] = vals
    return res


runs = {}
for f in sorted(glob.glob(os.path.join(D, "C_r*_core*_*.ndjson"))):
    m = re.match(r"C_r(\d+)_core(\d+)_(\S+)\.ndjson", os.path.basename(f))
    runs[(int(m[1]), int(m[2]), m[3])] = load(f)


def po(x):
    n, cpu = x[0], x[1]
    return f"{n:>3} {cpu / n:6.0f}" if n else f"{0:>3} {'-':>6}"


print(f"skip {SKIP} windows; us. per-occ = section CPU / n; /tick = section CPU / ticks")
print(f"{'r':>2} {'c':>1} {'bin':8} {'tk':>3} {'procCPU mean':>12} {'med':>6} | power_fan /tick wall/tick |"
      f" fast n per-occ | scan n per-occ | fanread n CPU/read | input n per-occ | fault n per-occ |"
      f" ina_power n per-occ wall | ina_volt n per-occ wall | ina_curr n per-occ wall")
for k in sorted(runs, key=lambda k: (k[1], k[0], k[2])):
    r = runs[k]; t = r["ticks"]
    pf = r["power_fan"]; fa = r["power.fan_fast"]; sc = r["power.fan_scan"]
    nread = fa[0] + sc[0]; cread = fa[1] + sc[1]
    line = (f"{k[0]:>2} {k[1]:>1} {k[2]:8} {t:>3} {r['proc_mean']:>12.0f} {r['proc_med']:>6.0f} |"
            f" {pf[1] / t:>8.0f} {pf[2] / t:>9.0f} | {po(fa)} | {po(sc)} | {nread:>3} {cread / max(nread, 1):6.0f} |"
            f" {po(r['power.fan_input'])} | {po(r['power.fan_fault'])} |")
    for s in ("power.ina_power", "power.ina_volt", "power.ina_curr"):
        n, cpu, wall = r[s]
        line += f" {n:>3} {cpu / n if n else 0:5.0f} {wall / n if n else 0:6.0f} |"
    print(line)

print("\nper core and bin, mean over rounds: power_fan us/tick CPU, wall; fan CPU per read; fast per-occ; INA wall per collect")
agg = {}
for (rr, c, b), r in runs.items():
    t = r["ticks"]; fa = r["power.fan_fast"]; sc = r["power.fan_scan"]
    ina_wall = sum(r[s][2] for s in ("power.ina_power", "power.ina_volt", "power.ina_curr")) / max(r["power.ina_curr"][0], 1)
    ina_cpu = sum(r[s][1] for s in ("power.ina_power", "power.ina_volt", "power.ina_curr")) / max(r["power.ina_curr"][0], 1)
    agg.setdefault((c, b), []).append((r["power_fan"][1] / t, r["power_fan"][2] / t,
                                       (fa[1] + sc[1]) / max(fa[0] + sc[0], 1), fa[1] / max(fa[0], 1),
                                       ina_wall, ina_cpu, r["proc_mean"], r["proc_med"]))
for k in sorted(agg):
    v = agg[k]
    cols = list(zip(*v))
    print(f"core{k[0]} {k[1]:8} power_fan cpu/tick {[round(x) for x in cols[0]]} wall/tick {[round(x) for x in cols[1]]}"
          f" fanCPU/read {[round(x) for x in cols[2]]} fast/occ {[round(x) for x in cols[3]]}"
          f" INA wall/collect {[round(x) for x in cols[4]]} INA cpu/collect {[round(x) for x in cols[5]]}"
          f" proc mean {[round(x) for x in cols[6]]} med {[round(x) for x in cols[7]]}")

print("\nvalues from stdout (all ticks): fan max/min, power mean, voltage mean, current mean, n")
for k in sorted(runs, key=lambda k: (k[1], k[0], k[2])):
    v = runs[k]["vals"]
    if not v["p"]:
        continue
    f = [x for x in v["fan"] if x is not None]; p = [x for x in v["p"] if x is not None]
    vv = [x for x in v["v"] if x is not None]; ii = [x for x in v["i"] if x is not None]
    print(f"r{k[0]} core{k[1]} {k[2]:8} fan {min(f)}-{max(f)} power {st.mean(p):.3f} ({min(p):.3f}-{max(p):.3f})"
          f" V {st.mean(vv):.3f} I {st.mean(ii):.3f} n {len(p)}")
