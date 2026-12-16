#!/usr/bin/env python3
"""X31 side by side: base and cand stream at the same time (--stream 1000); per tick compare the
CPU and memory fields. Usage: cpumem_sbs.py <base> <cand> <secs>. Tick i of each build reads
about the same moment (start within a few ms), so CPU % differ only by window jitter."""
import json, statistics as st, subprocess, sys, threading
B, C, SECS = sys.argv[1:4]
args = ["--stream", "1000", "--duration", SECS]
procs = {n: subprocess.Popen([b] + args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
         for n, b in (("b", B), ("c", C))}
res = {}
def drain(n):
    res[n] = procs[n].communicate()[0].splitlines()
ts = [threading.Thread(target=drain, args=(n,)) for n in procs]
for t in ts: t.start()
for t in ts: t.join()
ob, oc = [json.loads(l) for l in res["b"]], [json.loads(l) for l in res["c"]]
print(f"ticks base={len(ob)} cand={len(oc)}")
CPU = ["total_load_pct", "big_cluster_load_pct", "little_cluster_load_pct", "user_pct", "system_pct", "iowait_pct", "idle_pct"]
MEM = ["total_bytes", "used_bytes", "available_bytes", "free_bytes", "swap_total_bytes", "swap_used_bytes"]
diff = {k: [] for k in CPU + MEM}; core = []; ncore = set(); start_skew = []
for sb, sc in zip(ob, oc):
    start_skew.append(sc["timestamp_unix_ms"] - sb["timestamp_unix_ms"])
    for k in CPU: diff[k].append((sb["cpu"][k], sc["cpu"][k]))
    for k in MEM: diff[k].append((sb["memory"][k], sc["memory"][k]))
    pb, pc = sb["cpu"]["per_core_pct"], sc["cpu"]["per_core_pct"]
    ncore.add((len(pb), len(pc)))
    core += [(x, y) for x, y in zip(pb, pc)]
print(f"timestamp skew cand - base ms: median {st.median(start_skew)} min {min(start_skew)} max {max(start_skew)}")
print(f"per_core_pct lengths (base, cand): {sorted(ncore)}")
def row(k, pairs, unit=""):
    d = [abs(a - b) for a, b in pairs]
    eq = sum(a == b for a, b in pairs)
    mb, mc = st.mean(a for a, _ in pairs), st.mean(b for _, b in pairs)
    print(f"  {k:24} n {len(pairs):3}  equal {eq:3}  mean base {mb:14.3f} cand {mc:14.3f}  |diff| mean {st.mean(d):10.3f} max {max(d):12.3f}{unit}")
print("CPU fields (pp):")
for k in CPU: row(k, diff[k])
row("per_core_pct (all cores)", core)
print("first tick per_core base", ob[0]["cpu"]["per_core_pct"], "cand", oc[0]["cpu"]["per_core_pct"])
print("Memory fields (bytes):")
for k in MEM: row(k, diff[k])
