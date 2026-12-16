#!/usr/bin/env python3
"""X28 summaries. Usage: x28sum.py <run-dir>
M_r<r>_c<c>_<build>_<tool>.jsonl  hook-off MCP latency (60 single calls 1 s apart)
H_c<c>_<build>_diag.{jsonl,prof}  hook-on MCP: thermals section per call
S_r<r>_c<c>_<build>.ndjson        hook-on stream 1000: thermals per tick, process CPU per tick
Percentiles: linear interpolation on the sorted values (p90 = value at 0.9 * (n - 1))."""
import glob, json, os, re, statistics as st, sys

D = sys.argv[1]


def pct(v, q):
    v = sorted(v)
    if not v:
        return float("nan")
    k = q * (len(v) - 1)
    lo = int(k)
    hi = min(lo + 1, len(v) - 1)
    return v[lo] + (v[hi] - v[lo]) * (k - lo)


def jl(path):
    return [json.loads(l) for l in open(path) if l.strip()]


print("== MCP latency, hook off, 60 single calls 1 s apart (ms): median / p90 / max; process CPU ms")
rows = {}
for f in sorted(glob.glob(os.path.join(D, "M_r*_c*_*_*.jsonl"))):
    r, c, b, t = re.search(r"M_r(\d)_c(\d)_(\w+?)_(diag|snap)\.jsonl", f).groups()
    data = jl(f)
    lat = [x["lat_ms"] for x in data if x.get("kind") == "single"]
    cpu = [x["cpu_ms_total"] for x in data if x.get("process")][0]
    rows[(c, t, r, b)] = (st.median(lat), pct(lat, .9), max(lat), cpu, len(lat))
for c in "25":
    for t in ("diag", "snap"):
        for r in "123":
            if (c, t, r, "s1") not in rows or (c, t, r, "x28") not in rows:
                continue
            a, b = rows[(c, t, r, "s1")], rows[(c, t, r, "x28")]
            print(f"cpu{c} {t} r{r}: s1 {a[0]:6.2f} / {a[1]:6.2f} / {a[2]:6.2f} cpu {a[3]:6.1f} (n {a[4]})"
                  f"  ->  x28 {b[0]:6.2f} / {b[1]:6.2f} / {b[2]:6.2f} cpu {b[3]:6.1f}"
                  f"   d median {b[0]-a[0]:+6.2f} p90 {b[1]-a[1]:+6.2f} max {b[2]-a[2]:+6.2f}")


def sect(dump, name):
    for k, v in dump["sections"].items():
        if k.endswith("/" + name) or k == name:
            return v
    return None


def dist(vals):
    return f"p50 {pct(vals,.5):7.0f} p90 {pct(vals,.9):7.0f} max {max(vals):7.0f}"


print("\n== MCP hook on, per call (us): thermals wall / CPU, slow-zone reads; call latency ms")
for f in sorted(glob.glob(os.path.join(D, "H_*_diag.jsonl"))):
    pre = f[:-6]
    calls = [x for x in jl(f) if x.get("kind") == "single"]
    dumps = jl(pre + ".prof")
    tw, tc, sl, slw = [], [], [], []
    for x in calls:
        d = dumps[x["dump"]]
        s = sect(d, "thermals")
        tw.append(s["wall_us"]); tc.append(s["cpu_us"])
        ss = sect(d, "thermals.slow")
        slw.append(ss["wall_us"] if ss else 0)
    lat = [x["lat_ms"] for x in calls]
    print(f"{os.path.basename(pre)}: thermals wall {dist(tw)} | cpu {dist(tc)} | mean wall {st.mean(tw):.0f} cpu {st.mean(tc):.0f}"
          f" | latency p50 {pct(lat,.5):.2f} p90 {pct(lat,.9):.2f} max {max(lat):.2f} (n {len(calls)})")

print("\n== Stream 1000, hook on, 59 ticks after the first (us per tick)")
for f in sorted(glob.glob(os.path.join(D, "S_r*_c*_*.ndjson"))):
    dumps = jl(f)[1:]
    tw = [sect(d, "thermals")["wall_us"] for d in dumps]
    tc = [sect(d, "thermals")["cpu_us"] for d in dumps]
    slow = [(sect(d, "thermals.slow") or {}).get("wall_us", 0) for d in dumps]
    pc = [d["proc_cpu_us"] for d in dumps]
    big = sum(1 for w in tw if w > 10000)
    print(f"{os.path.basename(f)}: n {len(dumps)} thermals wall {dist(tw)} | cpu {dist(tc)} mean {st.mean(tc):.0f}"
          f" | ticks > 10 ms {big} | process CPU mean {st.mean(pc):.0f} median {st.median(pc):.0f}")
