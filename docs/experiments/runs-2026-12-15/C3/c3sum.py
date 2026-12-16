#!/usr/bin/env python3
"""Summarize runs/C3: stream bench per round and build, TUI runs. usage: c3sum.py <runs/C3>"""
import json, glob, os, sys, statistics
R = sys.argv[1]
def recs(f):
    for l in open(f):
        try:
            r = json.loads(l)
        except ValueError:
            continue
        if "cpu_ms_per_tick" in r or "cpu_pct_one_core" in r:
            yield r
print("== bench.py --quick --only stream (hook off), ms CPU per tick")
rows = {}
for f in sorted(glob.glob(os.path.join(R, "B_stream_*_r*.jsonl"))):
    b, rnd = os.path.basename(f)[9:-6].rsplit("_", 1)
    for r in recs(f):
        rows.setdefault(r["test"], {}).setdefault(b, {})[rnd] = r
        print("  %-3s %-3s %-42s %6.2f  maxrss %5d  rss_fd5 %s  gap_max %.1f" % (rnd, b, r["test"], r["cpu_ms_per_tick"], r["maxrss_kb"], r["rss_fd_tick5"], r["gap_ms_max"]))
print("== per test: s3 r1/r2 (mean) vs s2 r1/r2 (mean), delta")
for t, d in rows.items():
    s3 = [d["s3"][k]["cpu_ms_per_tick"] for k in sorted(d.get("s3", {}))]
    s2 = [d["s2"][k]["cpu_ms_per_tick"] for k in sorted(d.get("s2", {}))]
    if s3 and s2:
        print("  %-42s s3 %s (%.2f)  s2 %s (%.2f)  delta %+.2f" % (t, "/".join("%.2f" % x for x in s3), statistics.mean(s3), "/".join("%.2f" % x for x in s2), statistics.mean(s2), statistics.mean(s3) - statistics.mean(s2)))
tf = sorted(glob.glob(os.path.join(R, "T_tui_*_r*.jsonl")))
if tf:
    print("== bench.py --only tui (60 s), % of one core")
    by = {}
    for f in tf:
        b, rnd = os.path.basename(f)[6:-6].rsplit("_", 1)
        for r in recs(f):
            by.setdefault(b, []).append(r["cpu_pct_one_core"])
            print("  %-3s %-3s %s" % (rnd, b, {k: v for k, v in r.items() if k != "label"}))
    for b, v in sorted(by.items()):
        print("  %-3s mean %.2f %%  (%s)" % (b, statistics.mean(v), " / ".join("%.2f" % x for x in v)))
