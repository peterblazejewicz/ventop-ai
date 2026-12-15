#!/usr/bin/env python3
"""X29 discovery summary. For each launch and build: first tick that shows the client.
npu: the pid in hexagon_npu.active_processes; drm: gpu.vram_used_mb >= baseline + 48 MB (the client
holds 64 MB; baseline = max over the 3 ticks before launch).
Times in ms relative to launch; 'ticks after open' = stream ticks with t_open < ts <= first seen.
usage: disc_sum.py <dir> <kind> <tag> <label>..."""
import json, sys
d, kind, tag, labels = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:]
launches = [json.loads(l) for l in open(f"{d}/D_{kind}_{tag}_launches.jsonl")]
streams = {}
for lb in labels:
    rows = []
    for line in open(f"{d}/D_{kind}_{tag}_{lb}.ndjson"):
        s = json.loads(line)
        rows.append((s["timestamp_unix_ms"], [p["pid"] for p in s["hexagon_npu"]["active_processes"]],
                     s["gpu"].get("vram_used_mb")))
    streams[lb] = rows
print(f"{kind} {tag}: per launch, ms after launch (exec, open) and per build: first seen ms after launch "
      f"[ticks after open]")
agg = {lb: [] for lb in labels}
for L in launches:
    lt, op, end = L["t_launch"], L["t_open"], L["t_end"]
    cells = []
    for lb in labels:
        rows = streams[lb]
        seen = None
        if kind == "npu":
            for ts, pids, _ in rows:
                if lt <= ts <= end + 500 and L["pid"] in pids:
                    seen = ts; break
        else:
            pre = [v for ts, _, v in rows if lt - 3200 <= ts < lt and v is not None]
            base = max(pre) if pre else None
            for ts, _, v in rows:
                if base is not None and lt <= ts <= end + 500 and v is not None and v >= base + 48:
                    seen = ts; break
        if seen is None or op is None:
            cells.append(f"{lb}: not seen" if seen is None else f"{lb}: {seen - lt} [open?]")
            agg[lb].append(None)
        else:
            k = sum(1 for ts, _, _ in rows if op < ts <= seen)
            cells.append(f"{lb}: {seen - lt:6d} [{k}]")
            agg[lb].append(k)
    ex = None if L["t_exec"] is None else L["t_exec"] - lt
    o = None if op is None else op - lt
    print(f'#{L["i"]:2d} {L["variant"]:7} d={L["delay"]:.1f} pid {L["pid"]} exec {ex} open {o} life {end - lt} | '
          + " | ".join(cells))
for lb in labels:
    ks = agg[lb]
    seen = [k for k in ks if k is not None]
    print(f"{lb}: launches {len(ks)}, seen {len(seen)}, ticks after open: {sorted(seen)}, "
          f"max {max(seen) if seen else None}, late (> 3 ticks) {sum(1 for k in seen if k > 3)}, "
          f"not seen {len(ks) - len(seen)}")
