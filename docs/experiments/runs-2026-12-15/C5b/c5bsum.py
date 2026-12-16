#!/usr/bin/env python3
"""C5b summary: bench stream s4 vs s5 (p1 s4,s5; p2 s5,s4) and fan / power fields of the side-by-side raw run."""
import json, glob, os, re, statistics as st, sys
D = sys.argv[1] if len(sys.argv) > 1 else "."
b = {}
for f in sorted(glob.glob(os.path.join(D, "G_stream_p*_*.jsonl"))):
    p, lab = re.search(r"G_stream_p(\d)_(\w+)\.jsonl", f).groups()
    for l in open(f):
        if l.startswith("{"):
            r = json.loads(l)
            b.setdefault(r["test"], {}).setdefault(lab, []).append((p, r["cpu_ms_per_tick"]))
print("bench --quick --only stream, ms CPU per tick (p1 / p2, mean)")
for t, v in b.items():
    s4 = [x for _, x in sorted(v["s4"])]; s5 = [x for _, x in sorted(v["s5"])]
    print(f"  {t:42s} s4 {s4[0]:.2f}/{s4[1]:.2f} ({st.mean(s4):.2f})  s5 {s5[0]:.2f}/{s5[1]:.2f} ({st.mean(s5):.2f})  s5-s4 {st.mean(s5)-st.mean(s4):+.2f}")


def find(o, key, path=""):
    if isinstance(o, dict):
        for k, v in o.items():
            p = f"{path}.{k}" if path else k
            if k == key or (key.endswith("*") and k.startswith(key[:-1])):
                yield p, v
            yield from find(v, key, p)
    elif isinstance(o, list):
        for i, v in enumerate(o):
            yield from find(v, key, f"{path}[{i}]")

for lab in ("s4", "s5"):
    rows = [json.loads(l) for l in open(os.path.join(D, f"P_pair_{lab}.ndjson")) if l.startswith("{")]
    fans = [[v for _, v in find(r, "fan_rpm")] for r in rows]
    pw = [[v for _, v in find(r, "board_power_watts")] for r in rows]
    flat_f = [x for f in fans for x in f if isinstance(x, (int, float))]
    flat_p = [x for f in pw for x in f if isinstance(x, (int, float))]
    dec = max(len(repr(x).split(".")[1]) if "." in repr(x) else 0 for x in flat_p) if flat_p else None
    print(f"{lab}: ticks {len(rows)}, fan_rpm paths {sorted({p for r in rows for p, _ in find(r, 'fan_rpm')})}")
    print(f"   fan_rpm min/max/mean {min(flat_f)}/{max(flat_f)}/{st.mean(flat_f):.0f}, zero values {sum(1 for x in flat_f if x == 0)}")
    print(f"   board_power_watts n {len(flat_p)} min/max/mean {min(flat_p):.3f}/{max(flat_p):.3f}/{st.mean(flat_p):.4f}, max decimals {dec}")
    print(f"   fan per tick: {[f[0] if f else None for f in fans]}")
