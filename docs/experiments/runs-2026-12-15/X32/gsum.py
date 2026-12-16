"""Summarise X30 guard runs (hook off): bench.py --quick --only stream and pinned MCP cpu2."""
import glob
import json
import os
import sys

d = sys.argv[1]


def load(f):
    out = {}
    for line in open(f, errors="replace"):
        line = line.strip()
        if line.startswith("{"):
            x = json.loads(line)
            out[x["test"]] = x
    return out


print("stream (bench.py --quick --only stream): ms/tick base -> cand, rss_kb/fds at tick 5, maxrss, max gap")
for r in ("r1", "r2"):
    b = load(os.path.join(d, f"G_stream_{r}_base.jsonl"))
    c = load(os.path.join(d, f"G_stream_{r}_cand.jsonl"))
    for t in b:
        x, y = b[t], c.get(t, {})
        print(
            f"  {r} {t:40} {x['cpu_ms_per_tick']:6.2f} -> {y.get('cpu_ms_per_tick', 0):6.2f} ({y.get('cpu_ms_per_tick', 0) - x['cpu_ms_per_tick']:+.2f})"
            f"  {x['rss_fd_tick5']} -> {y.get('rss_fd_tick5')}  maxrss {x['maxrss_kb']}/{y.get('maxrss_kb')}  gap {x['gap_ms_max']}/{y.get('gap_ms_max')}  ticks {x['ticks']}/{y.get('ticks')}"
        )
print("\nMCP pinned cpu2 (30 calls): base -> cand")
for r in ("r1", "r2"):
    b = load(os.path.join(d, f"G_mcp_c2_{r}_base.jsonl"))
    c = load(os.path.join(d, f"G_mcp_c2_{r}_cand.jsonl"))
    for t in b:
        x, y = b[t], c.get(t, {})
        if "lat_ms_med" in x:
            print(f"  {r} {t:30} med {x['lat_ms_med']:6.2f} -> {y['lat_ms_med']:6.2f}  p90 {x['lat_ms_p90']:6.2f} -> {y['lat_ms_p90']:6.2f}")
        else:
            print(f"  {r} {t:30} cpu_ms {x['cpu_ms_total']} -> {y['cpu_ms_total']}  maxrss {x['maxrss_kb']} -> {y['maxrss_kb']}  fds end {x['rss_fd_end']} -> {y['rss_fd_end']}")
