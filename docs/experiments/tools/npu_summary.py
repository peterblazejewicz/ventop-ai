#!/usr/bin/env python3
"""Summarise an npu_probe_check run: one line per tick of the NPU-related fields."""
import json, sys
pre = sys.argv[1]
print("t  activity_status              src            procs slot_state         glink/s pwr+W  vram_mb est poll% npuC")
t0 = None
for line in open(pre + "-stream.ndjson"):
    s = json.loads(line)
    h = s["hexagon_npu"]
    t0 = t0 or s["timestamp_unix"]
    ap = h["active_processes"]
    slot = ap[0].get("engine_metrics", {}).get("slot_state") if ap and ap[0].get("engine_metrics") else None
    print(f'{s["timestamp_unix"]-t0:3d} {h["activity_status"]:28} {h["activity_source"]:14} {len(ap):5} {str(slot):18} '
          f'{h.get("glink_interrupts_per_sec", 0):7} {h["power_above_idle_w"]:5} {str(h["vram_allocated_mb"]):7} '
          f'{"y" if h["vram_is_estimated"] else "n":3} {h["polling_cpu_pct"]:5} {h["silicon_thermals"].get("peak_celsius")}')
for kind in ("user", "root"):
    try:
        h = json.load(open(f"{pre}-{kind}.json"))["hexagon_npu"]
    except Exception as e:
        print(kind, "json:", e); continue
    p = h["active_processes"][0] if h["active_processes"] else {}
    print(f'{kind}: available={h["is_available"]} state={h["remoteproc_state"]} status={h["activity_status"]} '
          f'dma_buf_mb={h["dma_buf_allocated_mb"]} vram_mb={h["vram_allocated_mb"]} est={h["vram_is_estimated"]} '
          f'proc={p.get("name")} model={p.get("model_name")} dev={p.get("target_device")} devices={p.get("devices")} '
          f'port={p.get("port")} ctx={p.get("context_size")} slot={(p.get("engine_metrics") or {}).get("slot_state")}')
