import json, sys, glob, os
d = sys.argv[1]
rows = {}
for f in sorted(glob.glob(os.path.join(d, sys.argv[2] if len(sys.argv) > 2 else "int_r*_*.jsonl"))):
    r, b = os.path.basename(f).rsplit(".", 1)[0].split("_")[-2:]
    for line in open(f):
        try: rec = json.loads(line)
        except Exception: continue
        if "test" in rec:
            rows[(rec["test"], r, b)] = rec
tests = sorted({k[0] for k in rows})
print(f"{'test':38} {'round':5} {'base ms/tick':>12} {'cand ms/tick':>12} {'delta':>7}  base rss_kb/fds@5  cand rss_kb/fds@5  maxrss b/c")
for t in tests:
    for r in sorted({k[1] for k in rows}):
        a, c = rows.get((t, r, "base")), rows.get((t, r, "cand"))
        if not a or not c: continue
        print(f"{t:38} {r:5} {a['cpu_ms_per_tick']:12.2f} {c['cpu_ms_per_tick']:12.2f} {c['cpu_ms_per_tick']-a['cpu_ms_per_tick']:7.2f}  {str(a['rss_fd_tick5']):17} {str(c['rss_fd_tick5']):17} {a['maxrss_kb']}/{c['maxrss_kb']}  ticks {a['ticks']}/{c['ticks']} gap {a['gap_ms_max']}/{c['gap_ms_max']}")
