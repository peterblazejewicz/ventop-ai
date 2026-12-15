"""X06 summary: per-section occurrences, per-occurrence and amortised CPU, process CPU per tick.

usage: x06sum.py <dir with C_r<r>_core<c>_<bin>.ndjson> [skip windows, default 1]
"""
import glob
import json
import os
import re
import statistics as st
import sys

D = sys.argv[1]
SKIP = int(sys.argv[2]) if len(sys.argv) > 2 else 1
SECS = ["gpu.rescan", "gpu.rescan.relist", "gpu.rescan.walk", "npu.rescan", "npu.rescan.walk",
        "proc_sweep"]


def load(f):
    rows = [json.loads(l) for l in open(f) if l.startswith('{"edgetop_prof"')][SKIP:]
    ticks = sum(r["ticks"] for r in rows)
    res = {"windows": len(rows), "ticks": ticks,
           "proc_mean": sum(r["proc_cpu_us"] for r in rows) / ticks,
           "proc_med": st.median(r["proc_cpu_us"] / r["ticks"] for r in rows)}
    for s in SECS:
        n = cpu = 0
        for r in rows:
            for p, v in r["sections"].items():
                if p.split("/")[-1] == s:
                    n += v["n"]
                    cpu += v["cpu_us"]
        res[s] = (n, cpu)
    return res


runs = {}
for f in sorted(glob.glob(os.path.join(D, "C_r*_core*_*.ndjson"))):
    m = re.match(r"C_r(\d+)_core(\d+)_(\S+)\.ndjson", os.path.basename(f))
    runs[(int(m[1]), int(m[2]), m[3])] = load(f)

print(f"skip {SKIP} windows; per-occ and amortised CPU in us; amort = section CPU / ticks")
hdr = f"{'r':>2} {'core':>4} {'bin':8} {'ticks':>5} {'procCPU/tick mean':>17} {'med':>6} |"
for s in SECS:
    hdr += f" {s}: n per-occ amort |"
hdr += " skipped(gpu,npu) | gpu+npu.rescan amort"
print(hdr)
for k in sorted(runs, key=lambda k: (k[1], k[0], k[2])):
    r = runs[k]
    line = f"{k[0]:>2} {k[1]:>4} {k[2]:8} {r['ticks']:>5} {r['proc_mean']:>17.0f} {r['proc_med']:>6.0f} |"
    for s in SECS:
        n, cpu = r[s]
        line += f" {n:3d} {cpu / n if n else 0:6.0f} {cpu / r['ticks']:5.0f} |"
    sk = (r["gpu.rescan"][0] - r["gpu.rescan.walk"][0], r["npu.rescan"][0] - r["npu.rescan.walk"][0])
    both = (r["gpu.rescan"][1] + r["npu.rescan"][1]) / r["ticks"]
    line += f" {sk[0]}/{r['gpu.rescan'][0]}, {sk[1]}/{r['npu.rescan'][0]} | {both:.0f}"
    print(line)

print("\nDelta candidate - base (us/tick): gpu+npu.rescan amortised, process CPU per tick mean")
for core in sorted({k[1] for k in runs}):
    for rnd in sorted({k[0] for k in runs}):
        b, c = runs.get((rnd, core, "x06base")), runs.get((rnd, core, "x06"))
        if not (b and c):
            continue
        rb = (b["gpu.rescan"][1] + b["npu.rescan"][1]) / b["ticks"]
        rc = (c["gpu.rescan"][1] + c["npu.rescan"][1]) / c["ticks"]
        print(f"core{core} r{rnd}: rescans {rb:.0f} -> {rc:.0f} ({rc - rb:+.0f}); "
              f"walks only {(b['gpu.rescan.walk'][1] + b['npu.rescan.walk'][1]) / b['ticks']:.0f} -> "
              f"{(c['gpu.rescan.walk'][1] + c['npu.rescan.walk'][1]) / c['ticks']:.0f}; "
              f"process CPU/tick {b['proc_mean']:.0f} -> {c['proc_mean']:.0f} ({c['proc_mean'] - b['proc_mean']:+.0f}), "
              f"median {b['proc_med']:.0f} -> {c['proc_med']:.0f}; "
              f"ex proc_sweep {b['proc_mean'] - b['proc_sweep'][1] / b['ticks']:.0f} -> "
              f"{c['proc_mean'] - c['proc_sweep'][1] / c['ticks']:.0f} "
              f"({(c['proc_mean'] - c['proc_sweep'][1] / c['ticks']) - (b['proc_mean'] - b['proc_sweep'][1] / b['ticks']):+.0f}); "
              f"sweeps {b['proc_sweep'][0]} vs {c['proc_sweep'][0]}")
