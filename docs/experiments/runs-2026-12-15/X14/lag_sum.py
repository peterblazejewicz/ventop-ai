#!/usr/bin/env python3
"""X14 lag summary. VRAM: per allocation, first tick with gpu.vram_used_mb >= value before + 48 MB
(64 MB buffer); exit: first tick with vram <= value before - 48 MB. Busy: per SIGCONT of the stopped
glxgears, first tick with gpu.duty_cycle_pct > 0 and first tick >= 30 % (the rise; running
glxgears gives about 70 %); mean busy over the 8 s active window and the
max tick. Lag = tick timestamp - event time (ms); ticks = stream ticks after the event up to it.
usage: lag_sum.py <dir> <tag> <label>..."""
import json, statistics as st, sys
d, tag, labels = sys.argv[1], sys.argv[2], sys.argv[3:]
evs = [json.loads(l) for l in open(f"{d}/L_{tag}_events.jsonl")]
rows = {lb: [(s["timestamp_unix_ms"], s["gpu"].get("duty_cycle_pct"), s["gpu"].get("vram_used_mb"))
             for s in map(json.loads, open(f"{d}/L_{tag}_{lb}.ndjson"))] for lb in labels}
def first(lb, t0, pred, until):
    rs = rows[lb]; before = [r for r in rs if r[0] < t0]
    if not before: return None
    ref = before[-1]
    n = 0
    for r in rs:
        if r[0] < t0: continue
        n += 1
        if r[0] > until: return None
        if pred(r, ref): return r[0] - t0, n, r
    return None
print(f"tag {tag}")
for i, e in enumerate(evs):
    k = e["ev"]
    if k not in ("alloc", "exit", "cont"): continue
    nxt = [x["ms"] for x in evs[i + 1:]]; until = nxt[0] if nxt else e["ms"] + 10000
    cells = []
    for lb in labels:
        if k == "alloc":
            res = first(lb, e["ms"], lambda r, ref: r[2] is not None and ref[2] is not None and r[2] >= ref[2] + 48, until)
        elif k == "exit":
            res = first(lb, e["ms"] - 200, lambda r, ref: r[2] is not None and ref[2] is not None and r[2] <= ref[2] - 48, e["ms"] + 6000)
        else:
            res = first(lb, e["ms"], lambda r, ref: (r[1] or 0) > 0, until)
        if res is None: cells.append(f"{lb} not seen"); continue
        lag, n, r = res
        extra = ""
        if k == "cont":
            rise = first(lb, e["ms"], lambda r, ref: (r[1] or 0) >= 30, until)
            extra = f"; >= 30 %: {rise[0]} ms ({rise[1]} ticks)" if rise else "; >= 30 %: not seen"
            win = [x[1] or 0 for x in rows[lb] if e["ms"] < x[0] <= until]
            extra += f"; busy mean {st.mean(win):.1f} max {max(win):.1f} n {len(win)} ticks {[round(x, 1) for x in win]}"
        cells.append(f"{lb} lag {lag} ms ({n} tick{'s' if n > 1 else ''}){extra}")
    print(f"{k:5} {e.get('i', '')} @ {e['ms']}: " + " | ".join(cells))
