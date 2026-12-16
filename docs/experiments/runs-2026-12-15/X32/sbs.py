#!/usr/bin/env python3
"""Strict side-by-side compare of tracked processes: base and cand stream at the same time.
Usage: sbs.py <base> <cand> <secs> <proc-patterns>. Per tick: pid set, then every field of each
tracked process; cpu-type fields are compared with a 0.5 pp tolerance and counted separately."""
import json, subprocess, sys
B, C, SECS, PAT = sys.argv[1:5]
args = ["--stream", "1000", "--duration", SECS, "--proc", PAT]
pb = subprocess.Popen([B] + args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
pc = subprocess.Popen([C] + args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
import threading
res = {}
def drain(name, proc):
    res[name] = proc.communicate()[0].splitlines()
ts = [threading.Thread(target=drain, args=(n, p)) for n, p in (("b", pb), ("c", pc))]
for t in ts: t.start()
for t in ts: t.join()
ob, oc = res["b"], res["c"]
print(f"ticks base={len(ob)} cand={len(oc)}")
exact = {}
cpu = {}
pidset_diff = 0
ev_b, ev_c = [], []
for i, (lb, lc) in enumerate(zip(ob, oc)):
    sb, sc = json.loads(lb), json.loads(lc)
    ev_b += [(e["event"], e["pid"], e["name"]) for e in sb.get("events", [])]
    ev_c += [(e["event"], e["pid"], e["name"]) for e in sc.get("events", [])]
    tb = {p["pid"]: p for p in sb.get("tracked_processes") or []}
    tc = {p["pid"]: p for p in sc.get("tracked_processes") or []}
    if set(tb) != set(tc):
        pidset_diff += 1
        print(f"tick {i}: pid set base={sorted(tb)} cand={sorted(tc)}")
        continue
    if i == 0:
        print("tracked:", [(p, tb[p]["name"]) for p in sorted(tb)])
    for pid in tb:
        for k in set(tb[pid]) | set(tc[pid]):
            vb, vc = tb[pid].get(k), tc[pid].get(k)
            if "cpu_pct" in k:
                d = cpu.setdefault(k, [0, 0, 0.0])
                d[0] += 1
                if abs((vb or 0) - (vc or 0)) > 0.5:
                    d[1] += 1
                d[2] = max(d[2], abs((vb or 0) - (vc or 0)))
            else:
                d = exact.setdefault(k, [0, 0])
                d[0] += 1
                if vb != vc:
                    d[1] += 1
print(f"ticks with a different pid set: {pidset_diff}")
for k, (n, bad) in sorted(exact.items()):
    print(f"  {k:24} compared {n:3}  different {bad}")
for k, (n, bad, mx) in sorted(cpu.items()):
    print(f"  {k:24} compared {n:3}  > 0.5 pp {bad}  max diff {mx:.3f} pp")
print("events base:", ev_b)
print("events cand:", ev_c)
