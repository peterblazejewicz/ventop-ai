"""X33 summary: GENI a90000.i2c autosuspend_delay_ms original (250) vs 1500, s4 on ventuno-one.
usage: python x33sum.py (in runs-2026-12-15/X33)"""
import glob, json, re, statistics as st

print("== Pinned MCP (bench.py --only mcp, 30 calls), median / p90 ms; process CPU ms for 60 calls")
for hook in ("off", "on"):
    for core in ("2", "5"):
        agg = {}
        for f in sorted(glob.glob(f"M_{hook}_core{core}_d*_r*.jsonl")):
            d, r = re.match(r"M_\w+_core\d_d(\d+)_r(\d)\.jsonl", f).groups()
            for l in open(f):
                if not l.startswith("{"):
                    continue
                j = json.loads(l)
                a = agg.setdefault(d, {})
                if j["test"] == "mcp get_ai_diagnostics":
                    a.setdefault("diag_med", []).append(j["lat_ms_med"]); a.setdefault("diag_p90", []).append(j["lat_ms_p90"])
                elif j["test"] == "mcp get_telemetry_snapshot":
                    a.setdefault("snap_med", []).append(j["lat_ms_med"])
                elif j["test"] == "mcp process":
                    a.setdefault("cpu_ms", []).append(j["cpu_ms_total"])
        for d in sorted(agg, key=int):
            a = agg[d]
            print(f"hook {hook:3} cpu{core} delay {d:>4}: " + "; ".join(f"{k} r1,r2 {v} mean {st.mean(v):.2f}" for k, v in a.items()))

print("\n== Hook on: per occurrence (windows after the first), wall us median / mean, cpu us mean")
SECS = ("collect", "power_fan", "power.ina_volt", "power.ina_curr", "power.ina_power", "thermals")
for core in ("2", "5"):
    for d in ("250", "1500"):
        for f in sorted(glob.glob(f"M_on_core{core}_d{d}_r*.prof.ndjson")):
            occ = {s: [] for s in SECS}
            cpu = {s: [] for s in SECS}
            lines = [json.loads(l) for l in open(f) if l.startswith('{"edgetop_prof"')][1:]
            for j in lines:
                for path, v in j["sections"].items():
                    if "get_ai_diagnostics" not in path:
                        continue
                    leaf = path.rsplit("/", 1)[-1]
                    if leaf in occ and v["n"]:
                        occ[leaf].append(v["wall_us"] / v["n"]); cpu[leaf].append(v["cpu_us"] / v["n"])
            r = f[-14:-12]
            parts = []
            for s in SECS:
                if occ[s]:
                    parts.append(f"{s} n={len(occ[s])} wall med {st.median(occ[s]):.0f} mean {st.mean(occ[s]):.0f} cpu {st.mean(cpu[s]):.0f}")
            print(f"cpu{core} delay {d:>4} {r}: " + " | ".join(parts))

print("\n== Board power, s4 --stream 1000 --duration 60 on cpu2 (W_*), first 2 ticks dropped")
for f in sorted(glob.glob("W_d*_r*.ndjson"), key=lambda x: (x[-6:], x)):
    rows = [json.loads(l) for l in open(f) if l.strip()][2:]
    p = [x["power_fan"]["board_power_watts"] for x in rows]
    i = [x["power_fan"]["board_current_a"] for x in rows]
    fan = [x["power_fan"].get("fan_rpm") for x in rows]
    print(f"{f}: ticks {len(p)} power mean {st.mean(p):.4f} median {st.median(p):.4f} sd {st.stdev(p):.4f} "
          f"sem {st.stdev(p)/len(p)**0.5*1000:.1f} mW; min {min(p):.3f} max {max(p):.3f}; current mean {st.mean(i)*1000:.1f} mA; fan rpm {sorted(set(fan))}")
