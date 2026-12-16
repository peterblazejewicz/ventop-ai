#!/usr/bin/env python3
"""C5 summary (ventuno-two): bench --quick s5/s4/051 x 2 passes, pinned MCP s4/s5 x 2 rounds, power pair."""
import json, statistics as st
def load(f):
    return [json.loads(l) for l in open(f) if l.startswith("{")]
LABS = ("s5", "s4", "051")
KEYS = {"oneshot--json": "cpu_ms_med", "oneshot--oneshot": "cpu_ms_med",
        "stream --stream 1000": "cpu_ms_per_tick", "stream --stream 200": "cpu_ms_per_tick",
        "stream --stream 1000 --proc gnome-shell": "cpu_ms_per_tick",
        "mcp get_ai_diagnostics": "lat_ms_med", "mcp get_telemetry_snapshot": "lat_ms_med",
        "mcp process": "cpu_ms_total", "tui 160x48": "cpu_pct_one_core"}
print("BENCH --quick (ventuno-two, hook off), p1 order s5 s4 051, p2 order s4 051 s5")
print(f"{'test':42s} {'metric':17s} " + " ".join(f"{l+' p1/p2 (mean)':>24s}" for l in LABS))
rows = {(l, p): {r["test"]: r for r in load(f"B_p{p}_{l}.jsonl")} for l in LABS for p in (1, 2)}
for t, k in KEYS.items():
    cells = []
    for l in LABS:
        v = [rows[(l, p)][t][k] for p in (1, 2)]
        cells.append(f"{v[0]:7.2f}/{v[1]:7.2f} ({st.mean(v):7.2f})")
    print(f"{t:42s} {k:17s} " + " ".join(f"{c:>24s}" for c in cells))
print("secondary (p1/p2): rss_fd_tick5 / rss_fd_5s, maxrss_kb, gap_ms_max")
for t in KEYS:
    for l in LABS:
        r1, r2 = rows[(l, 1)][t], rows[(l, 2)][t]
        sec = [(x, r1.get(x), r2.get(x)) for x in ("rss_fd_tick5", "rss_fd_5s", "rss_fd_end", "maxrss_kb", "gap_ms_max") if x in r1]
        print(f"  {t:42s} {l:4s} " + "; ".join(f"{x} {a}/{b}" for x, a, b in sec))
print("\nPINNED MCP (30 calls, bench.py --only mcp), r1 s4 first, r2 s5 first")
for core in (2, 5):
    for test, key, name in (("mcp get_ai_diagnostics", "lat_ms_med", "diag med"),
                            ("mcp get_ai_diagnostics", "lat_ms_p90", "diag p90"),
                            ("mcp get_telemetry_snapshot", "lat_ms_med", "snap med"),
                            ("mcp process", "cpu_ms_total", "proc cpu ms")):
        res = {}
        for b in ("s4", "s5"):
            for r in (1, 2):
                for d in load(f"M_mcp30_core{core}_{b}_r{r}.jsonl"):
                    if d["test"] == test:
                        res.setdefault(b, []).append(d[key])
        m = {b: st.mean(v) for b, v in res.items()}
        print(f"  cpu{core} {name:12s} s4 {res['s4']} ({m['s4']:.2f}) -> s5 {res['s5']} ({m['s5']:.2f})  d {m['s5']-m['s4']:+.2f}")
    fds = {b: [d.get('rss_fd_end') for r in (1, 2) for d in load(f"M_mcp30_core{core}_{b}_r{r}.jsonl") if d['test'] == 'mcp process'] for b in ("s4", "s5")}
    print(f"  cpu{core} rss_fd_end {fds}")
print("\nPOWER (side-by-side raw run, 20 s, --proc gnome-shell)")
def pw(f):
    return [s.get("power_fan", {}) for s in load(f)]
pa, pb = pw("P_pair_s4.ndjson"), pw("P_pair_s5.ndjson")
a = [p.get("board_power_watts") for p in pa]; b = [p.get("board_power_watts") for p in pb]
for lab, ps in (("s5", pb),):
    bad = [p for p in ps if p.get("board_power_watts") is not None and
           round(p["board_power_watts"] * 1000) != (round(p["board_voltage_v"] * 1000) * round(p["board_current_a"] * 1000) + 500) // 1000]
    print(f"  {lab}: ticks where power != round_mW(V x I): {len(bad)} of {len(ps)}")
same = [(x, y) for x, y in zip(pa, pb) if x.get("board_voltage_v") == y.get("board_voltage_v") and x.get("board_current_a") == y.get("board_current_a")]
ds = [(y["board_power_watts"] - x["board_power_watts"]) * 1000 for x, y in same]
print(f"  ticks with equal V and I in both builds: {len(same)}; s5 - s4 there mW: " + (f"min {min(ds):+.3f} max {max(ds):+.3f} mean {st.mean(ds):+.3f}" if ds else "-"))
print("  fan_rpm s4", sorted(set(p.get("fan_rpm") for p in pa)), "s5", sorted(set(p.get("fan_rpm") for p in pb)))
print("  s4", a); print("  s5", b)
dec = lambda v: len(repr(v).split(".")[1]) if v is not None and "." in repr(v) else 0
print("  max decimals s4", max(map(dec, a)), "s5", max(map(dec, b)))
d = [(y - x) * 1000 for x, y in zip(a, b) if x is not None and y is not None]
print(f"  s5 - s4 per tick mW: n {len(d)} median {st.median(d):+.1f} mean {st.mean(d):+.1f} min {min(d):+.1f} max {max(d):+.1f}")
print(f"  s4 mean {st.mean(x for x in a if x):.4f} W, s5 mean {st.mean(x for x in b if x):.4f} W")
print("\nTUI recheck (bench.py --quick --only tui, r1 s4 first, r2 s5 first): cpu_pct_one_core")
for b in ("s4", "s5"):
    v = [load(f"T_tui_{b}_r{r}.jsonl")[0]["cpu_pct_one_core"] for r in (1, 2)]
    print(f"  {b} {v} ({st.mean(v):.2f})")
