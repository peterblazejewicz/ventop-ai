#!/usr/bin/env python3
"""X14 pre-check: per DRM client pid, sample (max drm-engine-gpu ns, max drm-total-memory) over its
DRM fds once per second, as gpu.rs sums them, and report how often each value changes.
usage: idle_sample.py <seconds>"""
import os, re, sys, time
def clients():
    out = {}
    for d in os.listdir("/proc"):
        if not d.isdigit(): continue
        try:
            fds = [f for f in os.listdir(f"/proc/{d}/fd") if os.readlink(f"/proc/{d}/fd/{f}").startswith("/dev/dri/")]
        except OSError: continue
        if fds: out[int(d)] = fds
    return out
def sig(pid, fds):
    ns = mem = 0
    for f in fds:
        try: t = open(f"/proc/{pid}/fdinfo/{f}").read()
        except OSError: continue
        m = re.search(r"drm-engine-gpu:\s+(\d+)", t); ns = max(ns, int(m[1])) if m else ns
        m = re.search(r"drm-total-memory:\s+(\d+)\s*(\S*)", t)
        if m: mem = max(mem, int(m[1]) * {"KiB": 1024, "MiB": 1 << 20}.get(m[2], 1))
    return ns, mem
cl = clients(); prev = {}; ch = {p: [0, 0] for p in cl}; n = int(sys.argv[1])
names = {p: open(f"/proc/{p}/comm").read().strip() for p in cl}
for i in range(n):
    for p, fds in cl.items():
        s = sig(p, fds)
        if p in prev:
            ch[p][0] += s[0] != prev[p][0]; ch[p][1] += s[1] != prev[p][1]
        prev[p] = s
    time.sleep(1)
for p in cl:
    print(f"{p} {names[p]} fds={len(cl[p])} samples={n} engine_changes={ch[p][0]} mem_changes={ch[p][1]} last={prev[p]}")
