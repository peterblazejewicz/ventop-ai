#!/usr/bin/env python3
"""Per-zone value age from an strace log (-f -ttt -yy -e trace=pread64,write).

Usage: x28age.py <strace-log> <zone-types.txt> [skip-emits]
Age of a zone at an emit = time of the emit (first write to fd 1 after a gap of 50 ms)
minus the start of the last pread64 of that zone's temp file. Prints per zone: reads, age p50 /
max at the emits (s), and the slow-zone reads per collect (zones read between two emits)."""
import re, statistics as st, sys
from collections import Counter

LOG, TYPES = sys.argv[1], sys.argv[2]
SKIP = int(sys.argv[3]) if len(sys.argv) > 3 else 3
types = dict(l.split(None, 1) for l in open(TYPES).read().splitlines() if l.strip())
types = {k: v.strip() for k, v in types.items()}
pre = re.compile(r"^\d+\s+([\d.]+) pread64\(\d+</sys/devices/virtual/thermal/(thermal_zone\d+)/temp>")
wr = re.compile(r"^\d+\s+([\d.]+) write\(1<")
last, emits, reads = {}, [], Counter()
between = []  # zones read since the previous emit
cur = []
for line in open(LOG):
    m = pre.match(line)
    if m:
        t, z = float(m.group(1)), m.group(2)
        last[z] = t; reads[z] += 1; cur.append(z)
        continue
    m = wr.match(line)
    if m:
        t = float(m.group(1))
        if emits and t - emits[-1][0] < 0.05:
            continue
        emits.append((t, dict(last)))
        between.append(cur); cur = []
emits = emits[SKIP:]
between = between[SKIP:]
slow = sorted({z for z in types if any(k in types[z] for k in ("pmm86", "pmic", "sdram"))},
              key=lambda z: int(z[12:]))
print(f"emits used {len(emits)} (skipped {SKIP}); span {emits[-1][0]-emits[0][0]:.1f} s")
print(f"{'zone':15} {'type':24} reads  age p50   age max (s)")
allz = sorted(types, key=lambda z: int(z[12:]))
fast_max = []
for z in allz:
    ages = [t - seen[z] for t, seen in emits if z in seen]
    if not ages:
        continue
    if z in slow:
        print(f"{z:15} {types[z]:24} {reads[z]:5}  {st.median(ages):6.2f}  {max(ages):7.2f}")
    else:
        fast_max.append((max(ages), st.median(ages), z))
fm = max(fast_max)
print(f"fast zones ({len(fast_max)}): age p50 {st.median([x[1] for x in fast_max]):.2f} s, "
      f"max over all {fm[0]:.2f} s ({fm[2]} {types[fm[2]]})")
per = Counter(sum(1 for z in b if z in slow) for b in between)
print("slow-zone reads per collect (count: collects):", dict(sorted(per.items())))
