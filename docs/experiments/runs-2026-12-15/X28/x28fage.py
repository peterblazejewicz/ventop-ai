#!/usr/bin/env python3
"""Per-zone value age from an ftrace log (sys_enter_pread64 + sys_enter_write fd 1).

Usage: x28fage.py <trace> <fdmap> <zone-types.txt> [skip-emits]
Age of a zone at an emit = time of the emit (first stdout write after a 50 ms gap) minus the
last pread64 of that zone's temp fd. Prints per slow zone: reads, age p50 / max at the emits,
fast-zone ages, slow-zone reads per collect, and fast-zone reads per collect."""
import re, statistics as st, sys
from collections import Counter

TR, FDMAP, TYPES = sys.argv[1:4]
SKIP = int(sys.argv[4]) if len(sys.argv) > 4 else 3
types = {l.split(None, 1)[0]: l.split(None, 1)[1].strip() for l in open(TYPES) if l.strip()}
fd2z = {}
for l in open(FDMAP):
    m = re.search(r" (\d+) -> /sys/devices/virtual/thermal/(thermal_zone\d+)/temp", l)
    if m:
        fd2z[int(m.group(1))] = m.group(2)
ev = re.compile(r"\s(\d+\.\d+): sys_(pread64|write)\(fd: ([0-9a-f]+)")
last, emits, reads, cur, between = {}, [], Counter(), [], []
for line in open(TR):
    m = ev.search(line)
    if not m:
        continue
    t, sc, fd = float(m.group(1)), m.group(2), int(m.group(3), 16)
    if sc == "pread64":
        z = fd2z.get(fd)
        if z:
            last[z] = t; reads[z] += 1; cur.append(z)
    elif fd == 1:
        if emits and t - emits[-1][0] < 0.05:
            continue
        emits.append((t, dict(last))); between.append(cur); cur = []
emits, between = emits[SKIP:], between[SKIP:]
slow = [z for z in sorted(types, key=lambda z: int(z[12:])) if "pmm86" in types[z]]
print(f"emits used {len(emits)} (skipped {SKIP}); span {emits[-1][0]-emits[0][0]:.1f} s; zones mapped {len(fd2z)}")
print(f"{'zone':15} {'type':22} reads  age p50  age max (s)")
for z in slow:
    ages = [t - s[z] for t, s in emits if z in s]
    print(f"{z:15} {types[z]:22} {reads[z]:5}  {st.median(ages):6.2f}  {max(ages):6.2f}")
fast = [z for z in types if z not in slow]
fmax = max((max(t - s[z] for t, s in emits if z in s), z) for z in fast)
fp50 = st.median([t - s[z] for z in fast for t, s in emits if z in s])
print(f"other zones ({len(fast)}): reads {min(reads[z] for z in fast)}-{max(reads[z] for z in fast)}, "
      f"age p50 {fp50:.2f} s, max {fmax[0]:.2f} s ({types[fmax[1]]})")
print("slow-zone reads per collect:", dict(sorted(Counter(sum(z in slow for z in b) for b in between).items())))
print("collects with a fast-zone read:", sum(1 for b in between if any(z not in slow for z in b)), "of", len(between))
