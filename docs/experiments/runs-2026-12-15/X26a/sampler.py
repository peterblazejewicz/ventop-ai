#!/usr/bin/env python3
"""2 Hz sampler: wall time (ms), fan cooling-device cur_state, cpuss-0-0 temp. No hwmon fan reads.
usage: sampler.py <cooling_device dir> <thermal_zone dir> <seconds>"""
import sys, time
cd, tz, n = sys.argv[1], sys.argv[2], int(sys.argv[3])
t0 = time.time()
for i in range(n * 2):
    with open(cd + "/cur_state") as f: s = f.read().strip()
    with open(tz + "/temp") as f: t = f.read().strip()
    print(f"{int(time.time() * 1000)} {s} {t}", flush=True)
    time.sleep(max(0, t0 + (i + 1) * 0.5 - time.time()))
