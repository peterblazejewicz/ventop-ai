#!/usr/bin/env python3
"""Summarise X12 runs (x12mcp.py output): per core, pattern, tool and position, per build and
round: latency median / p90, process CPU per call (prof dump of that request) median / mean,
and the hook-on sections of the request (collect count, collect / serialize / write CPU).

Usage: x12sum.py <dir>   (files M_r<r>_c<core>_<build>.jsonl / .prof)
"""
import glob, json, os, re, statistics as st, sys
from collections import defaultdict

D = sys.argv[1]
BUILDS = ["x12base", "x12", "x12w"]


def p90(v):
    v = sorted(v)
    return v[max(0, -(-9 * len(v) // 10) - 1)]  # nearest rank


def load(prefix):
    dumps = {}
    for line in open(prefix + ".prof", errors="replace"):
        if line.startswith('{"edgetop_prof"'):
            d = json.loads(line)
            if d.get("ticks"):
                dumps[d["seq"]] = d
    rows, proc = [], None
    for line in open(prefix + ".jsonl"):
        r = json.loads(line)
        if r.get("process"):
            proc = r
            continue
        d = dumps[r["dump"]]
        sec = d["sections"]
        tool = "mcp.request/mcp." + r["tool"]
        r["cpu_us"] = d["proc_cpu_us"]
        r["collect"] = sec.get(tool + "/collect", {}).get("cpu_us")
        r["serialize"] = sec.get(tool + "/serialize", {}).get("cpu_us", 0)
        r["write"] = sec.get("mcp.request/write", {}).get("cpu_us", 0)
        r["write_wall"] = sec.get("mcp.request/write", {}).get("wall_us", 0)
        r["request"] = sec.get("mcp.request", {}).get("cpu_us", 0)
        rows.append(r)
    return rows, proc


data = defaultdict(list)  # (core, build, round) -> rows
procs = {}
for f in sorted(glob.glob(os.path.join(D, "M_r*_c*_*.jsonl"))):
    m = re.search(r"M_r(\d)_c(\d)_(\w+)\.jsonl$", f)
    r, core, b = int(m[1]), int(m[2]), m[3]
    rows, proc = load(f[:-6])
    data[(core, b, r)] = rows
    procs[(core, b, r)] = proc

rounds = sorted({k[2] for k in data})
KEYS = [("a", "get_ai_diagnostics", "first"), ("a", "get_telemetry_snapshot", "second"),
        ("b", "get_ai_diagnostics", "first"), ("b", "get_telemetry_snapshot", "second"),
        ("b", "get_telemetry_snapshot", "first"), ("b", "get_ai_diagnostics", "second"),
        ("c", "get_ai_diagnostics", "single"), ("c", "get_telemetry_snapshot", "single")]
SHORT = {"get_ai_diagnostics": "diag", "get_telemetry_snapshot": "snap"}


def sel(core, b, r, key):
    pat, tool, pos = key
    return [x for x in data[(core, b, r)] if x["pattern"] == pat and x["tool"] == tool and x["pos"] == pos]


def fmt(vals):
    return "/".join(f"{v:.2f}" if isinstance(v, float) else str(v) for v in vals)


for core in (2, 5):
    print(f"\n=== cpu{core}: per call, rounds r1/r2/r3 (mean of the 3) ===")
    print("latency ms median | p90 ; process CPU us per call median | mean ; collects/calls")
    for key in KEYS:
        label = f"{key[0]} {SHORT[key[1]]} {key[2]}"
        for b in BUILDS:
            lm, lp, cm, ca, nc = [], [], [], [], []
            for r in rounds:
                xs = sel(core, b, r, key)
                if not xs:
                    continue
                lat = [x["lat_ms"] for x in xs]; cpu = [x["cpu_us"] for x in xs]
                lm.append(st.median(lat)); lp.append(p90(lat))
                cm.append(st.median(cpu)); ca.append(round(st.mean(cpu)))
                nc.append(f"{sum(1 for x in xs if x['collect'] is not None)}/{len(xs)}")
            if not lm:
                continue
            print(f"  {label:18} {b:8} lat med {fmt(lm)} ({st.mean(lm):.2f})  p90 {fmt(lp)} ({st.mean(lp):.2f})"
                  f"  cpu med {fmt(cm)} ({st.mean(cm):.0f})  mean {fmt(ca)} ({st.mean(ca):.0f})  collects {' '.join(nc)}")

print("\n=== hook-on sections of the request, CPU us, median over the calls of the 3 rounds ===")
for core in (2, 5):
    for key in KEYS:
        label = f"{key[0]} {SHORT[key[1]]} {key[2]}"
        parts = []
        for b in BUILDS:
            xs = [x for r in rounds for x in sel(core, b, r, key)]
            if not xs:
                continue
            col = [x["collect"] for x in xs if x["collect"] is not None]
            parts.append(f"{b}: req {st.median([x['request'] for x in xs]):.0f} collect "
                         f"{(st.median(col) if col else 0):.0f} (n {len(col)}/{len(xs)}) ser "
                         f"{st.median([x['serialize'] for x in xs]):.0f} write {st.median([x['write'] for x in xs]):.0f}")
        if parts:
            print(f"cpu{core} {label:18} " + " | ".join(parts))

print("\n=== write section CPU us (median | mean per round) by tool, all patterns ===")
for core in (2, 5):
    for tool in ("get_telemetry_snapshot", "get_ai_diagnostics"):
        for b in BUILDS:
            med, mean, wall = [], [], []
            for r in rounds:
                xs = [x for x in data[(core, b, r)] if x["tool"] == tool and x["pattern"] != "warm"]
                if xs:
                    med.append(st.median([x["write"] for x in xs]))
                    mean.append(round(st.mean([x["write"] for x in xs])))
                    wall.append(st.median([x["write_wall"] for x in xs]))
            if med:
                print(f"cpu{core} {SHORT[tool]} {b:8} write cpu med {fmt(med)} ({st.mean(med):.1f}) mean {fmt(mean)}"
                      f" ({st.mean(mean):.1f}); wall med {fmt(wall)}")

print("\n=== process CPU ms (whole run: 2 warm + 180 calls), per round ===")
for core in (2, 5):
    for b in BUILDS:
        v = [procs[(core, b, r)]["cpu_ms_total"] for r in rounds if (core, b, r) in procs]
        if v:
            print(f"cpu{core} {b:8} {fmt(v)} (mean {st.mean(v):.1f})")
