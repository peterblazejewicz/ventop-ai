"""Per-leaf-section amortised CPU (us/tick), mean over rounds, x06 vs x25 per core; also n."""
import glob, json, os, re, sys
from collections import defaultdict
D = sys.argv[1]; SKIP = 1
agg = defaultdict(lambda: defaultdict(lambda: [0, 0, 0]))  # (core,bin) -> sec -> [n, cpu, ticks]
for f in glob.glob(os.path.join(D, "C_r*_core*_*.ndjson")):
    m = re.match(r"C_r(\d+)_core(\d+)_(\S+)\.ndjson", os.path.basename(f))
    rows = [json.loads(l) for l in open(f) if l.startswith('{"edgetop_prof"')][SKIP:]
    t = sum(r["ticks"] for r in rows)
    a = agg[(m[2], m[3])]
    a["_process"][1] += sum(r["proc_cpu_us"] for r in rows); a["_process"][2] += t
    for r in rows:
        for p, v in r["sections"].items():
            a[p][0] += v["n"]; a[p][1] += v["cpu_us"]
    for p in a: a[p][2] = a["_process"][2]
for core in ("2", "5"):
    b, c = agg[(core, "x06")], agg[(core, "x25")]
    print(f"core{core}: section  x06 n amort | x25 n amort | delta amort")
    rows = []
    for p in set(b) | set(c):
        tb = b["_process"][2]; tc = c["_process"][2]
        ab = b[p][1] / tb if p in b else 0; ac = c[p][1] / tc if p in c else 0
        rows.append((ac - ab, p, b[p][0] if p in b else 0, ab, c[p][0] if p in c else 0, ac))
    for d, p, nb, ab, nc, ac in sorted(rows, key=lambda x: -abs(x[0])):
        if abs(d) >= 30 or "adopt" in p:
            print(f"  {p:55} {nb:4} {ab:7.0f} | {nc:4} {ac:7.0f} | {d:+7.0f}")
