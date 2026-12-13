#!/usr/bin/env python3
"""Value parity of two ventop-ai builds: run both side by side and compare every leaf field.

Usage: parity.py <base-binary> <new-binary> [seconds] [extra args...]
Both builds run `--stream 1000 --duration N` at the same time, so tick i of each reads about the
same moment. Prints fields that only one build has, and numeric fields whose median over the run
differs by more than max(10 %, an absolute floor).
"""
import json, statistics, subprocess, sys, threading

BASE, NEW = sys.argv[1], sys.argv[2]
SECS = sys.argv[3] if len(sys.argv) > 3 else "15"
EXTRA = sys.argv[4:]
# Fields that differ by design or change every tick.
SKIP = ("timestamp", "uptime", "elapsed", "version", "run_facts", "cpu_ms", "ventop", "pid_self")
ABS_FLOOR = {"celsius": 2, "_c": 2, "rpm": 300, "watts": 0.5, "_w": 0.5, "pct": 3, "percent": 3,
             "_mb": 8, "_kb": 512, "per_sec": 50, "mhz": 1}


def flat(o, p="", out=None):
    out = {} if out is None else out
    if isinstance(o, dict):
        for k, v in o.items():
            flat(v, f"{p}.{k}", out)
    elif isinstance(o, list):
        # tracked processes and GPU clients: key list items by name/pid when possible
        for i, v in enumerate(o):
            key = i
            if isinstance(v, dict):
                key = v.get("name") or v.get("comm") or v.get("pid") or i
                if "pid" in v and "name" in v:
                    key = f"{v['name']}:{v['pid']}"
            flat(v, f"{p}[{key}]", out)
    else:
        out[p] = o
    return out


def run(binary):
    return subprocess.Popen([binary, "--stream", "1000", "--duration", SECS] + EXTRA,
                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)


pa, pb = run(BASE), run(NEW)
ra, rb = [], []


def drain(proc, rows):
    # Read both pipes at once: a full pipe would block one build and shift its ticks.
    for line in proc.stdout:
        if line.strip():
            rows.append(flat(json.loads(line)))


threads = [threading.Thread(target=drain, args=a) for a in ((pa, ra), (pb, rb))]
for t in threads:
    t.start()
for t in threads:
    t.join()
pa.wait(); pb.wait()
ra, rb = ra[2:], rb[2:]  # first ticks have no rate deltas yet
ka = set().union(*ra) if ra else set()
kb = set().union(*rb) if rb else set()
skip = lambda k: any(s in k for s in SKIP)
only_a = sorted(k for k in ka - kb if not skip(k))
only_b = sorted(k for k in kb - ka if not skip(k))
print(f"ticks base={len(ra)} new={len(rb)} fields base={len(ka)} new={len(kb)}")
print("only in base:", only_a or "-")
print("only in new:", only_b or "-")
diffs, same, checked = [], 0, 0
for k in sorted(ka & kb):
    if skip(k):
        continue
    va = [r[k] for r in ra if isinstance(r.get(k), (int, float)) and not isinstance(r.get(k), bool)]
    vb = [r[k] for r in rb if isinstance(r.get(k), (int, float)) and not isinstance(r.get(k), bool)]
    if not va or not vb:
        sa = {repr(r.get(k)) for r in ra}; sb = {repr(r.get(k)) for r in rb}
        if sa != sb and not (sa & sb):
            diffs.append((k, "/".join(sorted(sa))[:40], "/".join(sorted(sb))[:40]))
        continue
    checked += 1
    ma, mb = statistics.median(va), statistics.median(vb)
    floor = next((f for s, f in ABS_FLOOR.items() if s in k.lower()), 0.5)
    if abs(ma - mb) > max(floor, 0.10 * max(abs(ma), abs(mb))):
        diffs.append((k, round(ma, 3), round(mb, 3)))
    else:
        same += 1
print(f"numeric fields checked={checked} within tolerance={same}")
for k, a, b in diffs:
    print(f"DIFF {k}: base={a} new={b}")
