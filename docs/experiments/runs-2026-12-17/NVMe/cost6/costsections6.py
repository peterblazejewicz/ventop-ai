#!/usr/bin/env python3
"""NVMe cost check 2026-12-17: amortised CPU per tick of every profiled path (first window skipped),
base vs candidate per core over all rounds, plus the wall time per occurrence of the storage
sub-sections. usage: costsections.py <dir> [base] [cand]
Slice 6 copy (costsections6.py <dir> s6 nvme6): also lists storage.nvme_first."""
import glob
import json
import os
import re
import statistics as st
import sys

D = sys.argv[1]
BASE = sys.argv[2] if len(sys.argv) > 2 else "s6"
CAND = sys.argv[3] if len(sys.argv) > 3 else "nvme"
acc = {}
for f in sorted(glob.glob(os.path.join(D, "C_r*_core*_*.ndjson"))):
    m = re.match(r"C_r(\d+)_core(\d+)_(\S+)\.ndjson", os.path.basename(f))
    rows = [json.loads(line) for line in open(f) if line.startswith('{"edgetop_prof"')][1:]
    a = acc.setdefault((m[2], m[3]), {"ticks": 0, "cpu": {}, "wall": {}, "n": {}})
    for r in rows:
        a["ticks"] += r["ticks"]
        for p, v in r["sections"].items():
            a["cpu"][p] = a["cpu"].get(p, 0) + v["cpu_us"]
            a["n"][p] = a["n"].get(p, 0) + v["n"]
            a["wall"].setdefault(p, []).append(v["wall_us"] / max(v["n"], 1))
for core in ("2", "5"):
    b, c = acc[(core, BASE)], acc[(core, CAND)]
    print(f"\n== cpu{core}: amortised CPU us/tick, {BASE} ({b['ticks']} ticks) vs {CAND} ({c['ticks']} ticks); paths with |delta| >= 5 us or new")
    paths = sorted(set(b["cpu"]) | set(c["cpu"]))
    for p in paths:
        x = b["cpu"].get(p, 0) / b["ticks"]
        y = c["cpu"].get(p, 0) / c["ticks"]
        if p.count("/") <= 2 and (abs(y - x) >= 5 or p not in b["cpu"]):
            print(f"  {p:45} {x:7.0f} {y:7.0f} {y - x:+7.0f}")
    for p in paths:
        if re.search(r"storage\.(nvme_slow|nvme_first|mounts|statvfs)$", p) and p in c["wall"]:
            w = c["wall"][p]
            print(f"  wall per occurrence {p.split('/')[-1]}: n {c['n'][p]}, median {st.median(w):.0f} us, max {max(w):.0f} us")
