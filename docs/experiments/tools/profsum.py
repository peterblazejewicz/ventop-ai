#!/usr/bin/env python3
"""Summarise VENTOP_PROFILE stderr lines ("name=us name=us ...") into mean/p90/max per section."""
import statistics, sys
from collections import defaultdict
vals = defaultdict(list)
for line in open(sys.argv[1]):
    for tok in line.split():
        if "=" in tok:
            k, v = tok.split("=", 1)
            if v.isdigit():
                vals[k].append(int(v))
skip = int(sys.argv[2]) if len(sys.argv) > 2 else 2
print(f"{'section':12} {'n':>4} {'mean_us':>9} {'med_us':>8} {'p90_us':>8} {'max_us':>8}")
for k, v in sorted(vals.items(), key=lambda kv: -statistics.mean(kv[1][skip:] or kv[1])):
    w = v[skip:] or v
    s = sorted(w)
    print(f"{k:12} {len(w):4} {statistics.mean(w):9.0f} {statistics.median(w):8.0f} {s[int(0.9*(len(s)-1))]:8} {max(w):8}")
