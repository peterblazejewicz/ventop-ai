"""First tick that shows a new NPU process / a VRAM change, per stream file.
usage: first_seen.py npu <stream.ndjson>... | drm <client.txt> <stream.ndjson>..."""
import json, sys
mode = sys.argv[1]
if mode == "npu":
    for f in sys.argv[2:]:
        rows = [json.loads(l) for l in open(f) if l.startswith("{")]
        t0 = rows[0]["timestamp_unix_ms"]
        seen = [(i, r["timestamp_unix_ms"], [p["pid"] for p in r["hexagon_npu"]["active_processes"]])
                for i, r in enumerate(rows) if r["hexagon_npu"]["active_processes"]]
        first, last = (seen[0], seen[-1]) if seen else (None, None)
        print(f, "ticks", len(rows), "first seen", first and (first[0], first[1], first[2]),
              "last seen", last and (last[0], last[1]), "t0", t0)
else:
    meta = dict(l.split(None, 1) for l in open(sys.argv[2]) if l.startswith("client_"))
    cs, ce = int(meta["client_start_ms"]), int(meta["client_end_ms"])
    print("client", cs, "->", ce, meta.get("client_pid", "").strip())
    for f in sys.argv[3:]:
        rows = [json.loads(l) for l in open(f) if l.startswith("{")]
        base = [r["gpu"].get("vram_used_mb") for r in rows if r["timestamp_unix_ms"] < cs][-3:]
        ser = [(r["timestamp_unix_ms"] - cs, r["gpu"].get("vram_used_mb"), r["gpu"].get("duty_cycle_pct")) for r in rows]
        up = next((s for s in ser if s[0] >= 0 and s[1] is not None and base and s[1] > max(base)), None)
        down = next((s for s in ser if up and s[0] > up[0] and s[1] is not None and s[1] <= max(base)), None)
        print(f, "vram before", base, "first up (ms after start, MB)", up and up[:2], "back down", down and down[:2])
        print("   series ms/vram/duty:", [s for s in ser if -3000 <= s[0] <= 14000])
