"""Summarize runs-2026-12-17/V raw jsonl into the README table layouts. usage: summarize.py <dir>"""
import json, sys, glob, os, statistics
D = sys.argv[1]
VERS = ["v0.5.1", "v0.6.0", "v0.7.0"]
BOARDS = ["ventuno-one", "ventuno-two"]

def load(path):
    recs = {}
    for line in open(path):
        line = line.strip()
        if line.startswith("{"):
            r = json.loads(line); recs[r["test"]] = r
    return recs

r1 = {(b, v): load(os.path.join(D, b, f"{b}-run1-{v}.jsonl")) for b in BOARDS for v in VERS}
def pair(f):
    return " / ".join(str(f(r1[(b, v)])) for b in BOARDS) if False else None

def rng(vals):
    vals = sorted(set(vals)); return str(vals[0]) if len(vals) == 1 else f"{vals[0]}-{vals[-1]}"

rows = []
def fmt(x, nd):
    return f"{x:.{nd}f}" if nd is not None else str(x)
def row(name, getter, nd=1, both=True):
    cells = []
    for v in VERS:
        vals = [getter(r1[(b, v)]) for b in BOARDS]
        cells.append(" / ".join(fmt(x, nd) for x in vals) if both else rng(vals))
    rows.append(f"| {name} | " + " | ".join(cells) + " |")

row("`--stream 1000`: CPU ms per tick", lambda r: r["stream --stream 1000"]["cpu_ms_per_tick"])
row("`--stream 200`: % of one core", lambda r: r["stream --stream 200"]["cpu_pct_one_core"])
row("`--stream 1000 --proc gnome-shell`: CPU ms per tick", lambda r: r["stream --stream 1000 --proc gnome-shell"]["cpu_ms_per_tick"])
row("`--stream 1000 --proc gnome-shell`: open fds", lambda r: r["stream --stream 1000 --proc gnome-shell"]["rss_fd_tick5"][1], None, False)
row("TUI (160x48): % of one core", lambda r: r["tui 160x48"]["cpu_pct_one_core"])
# TUI fds: range over both boards, 5 s and end samples
cells = []
for v in VERS:
    vals = []
    for b in BOARDS:
        t = r1[(b, v)]["tui 160x48"]; vals += [t["rss_fd_5s"][1], t["rss_fd_end"][1]]
    cells.append(rng(vals))
rows.append("| TUI: open fds | " + " | ".join(cells) + " |")
row("`--json` one-shot: CPU ms, median of 10", lambda r: r["oneshot--json"]["cpu_ms_med"], 0)
cells = []
for v in VERS:
    cells.append(rng([f"{r1[(b, v)]['mcp get_telemetry_snapshot']['text_bytes']:,}" for b in BOARDS]))
rows.append("| MCP `get_telemetry_snapshot`: text bytes | " + " | ".join(cells) + " |")
print("## Run 1 (bench.py --quick), ventuno-one / ventuno-two\n")
print("| Mode | 0.5.1 (today) | 0.6.0 | 0.7.0 |\n|---|---:|---:|---:|")
print("\n".join(rows))

print("\n## Run 1 extra detail\n")
print("| board | version | stream1000 ms/tick | %core | stream200 % | proc ms/tick | proc fds | tui % | tui fds 5s/end | tui rss kB | json cpu ms | json wall ms | oneshot cpu ms | mcp diag med ms | mcp snap med ms | mcp cpu ms | snap bytes | diag bytes | stream1000 bytes/tick |")
print("|---|---|" + "---:|" * 17)
for b in BOARDS:
    for v in VERS:
        r = r1[(b, v)]
        s1, s2, sp, t = r["stream --stream 1000"], r["stream --stream 200"], r["stream --stream 1000 --proc gnome-shell"], r["tui 160x48"]
        print(f"| {b} | {v} | {s1['cpu_ms_per_tick']} | {s1['cpu_pct_one_core']} | {s2['cpu_pct_one_core']} | {sp['cpu_ms_per_tick']} | {sp['rss_fd_tick5'][1]} | {t['cpu_pct_one_core']} | {t['rss_fd_5s'][1]}/{t['rss_fd_end'][1]} | {t['maxrss_kb']} | {r['oneshot--json']['cpu_ms_med']} | {r['oneshot--json']['wall_ms_med']} | {r['oneshot--oneshot']['cpu_ms_med']} | {r['mcp get_ai_diagnostics']['lat_ms_med']} | {r['mcp get_telemetry_snapshot']['lat_ms_med']} | {r['mcp process']['cpu_ms_total']} | {r['mcp get_telemetry_snapshot']['text_bytes']} | {r['mcp get_ai_diagnostics']['text_bytes']} | {s1['bytes_per_tick']} |")

# Run 2
p2 = glob.glob(os.path.join(D, "ventuno-one", "ventuno-one-run2-*.jsonl"))
if p2:
    print("\n## Run 2 (pinned MCP, ventuno-one, bench.py --quick --only mcp, 10 calls per tool)\n")
    print("| core | version | round | diag med ms | snap med ms | process cpu ms | init ms |\n|---|---|---|---:|---:|---:|---:|")
    agg = {}
    for core in ("0", "5"):
        for v in VERS:
            for rd in ("1", "2"):
                f = os.path.join(D, "ventuno-one", f"ventuno-one-run2-core{core}-{v}-r{rd}.jsonl")
                if not os.path.exists(f): continue
                r = load(f)
                d, s, p = r["mcp get_ai_diagnostics"]["lat_ms_med"], r["mcp get_telemetry_snapshot"]["lat_ms_med"], r["mcp process"]
                agg.setdefault((core, v), []).append((d, s, p["cpu_ms_total"]))
                print(f"| {core} | {v} | {rd} | {d} | {s} | {p['cpu_ms_total']} | {p['init_ms']} |")
    def r2(vals, nd):
        a, b = min(vals), max(vals)
        return f"{a:.{nd}f} ms" if round(a, nd) == round(b, nd) else f"{a:.{nd}f}-{b:.{nd}f} ms"
    print("\n| MCP, server time (median) | 0.5.1 (today) | 0.6.0 | 0.7.0 |\n|---|---:|---:|---:|")
    for name, core, idx, nd in (("`get_ai_diagnostics`, big core 0", "0", 0, 1), ("`get_ai_diagnostics`, little core 5", "5", 0, 1),
                                ("`get_telemetry_snapshot`, big core 0", "0", 1, 2), ("`get_telemetry_snapshot`, little core 5", "5", 1, 2),
                                ("MCP process CPU, big core 0", "0", 2, 0), ("MCP process CPU, little core 5", "5", 2, 0)):
        print(f"| {name} | " + " | ".join(r2([x[idx] for x in agg.get((core, v), [(0, 0, 0)])], nd) for v in VERS) + " |")

p3 = sorted(glob.glob(os.path.join(D, "ventuno-two", "ventuno-two-run3-stream-*.jsonl")))
if p3:
    print("\n## Noise check: ventuno-two, one repeat of --only stream (run 3), primary run 1 value in brackets\n")
    print("| version | stream 1000 ms/tick | stream 200 % | --proc ms/tick | --proc fds |\n|---|---:|---:|---:|---:|")
    for f in p3:
        r = load(f); v = os.path.basename(f).split("-stream-")[1][:-6]; p = r1[("ventuno-two", v)]
        g = lambda rec, t, k: rec[t][k]
        print(f"| {v} | {g(r,'stream --stream 1000','cpu_ms_per_tick')} ({g(p,'stream --stream 1000','cpu_ms_per_tick')}) | "
              f"{g(r,'stream --stream 200','cpu_pct_one_core')} ({g(p,'stream --stream 200','cpu_pct_one_core')}) | "
              f"{g(r,'stream --stream 1000 --proc gnome-shell','cpu_ms_per_tick')} ({g(p,'stream --stream 1000 --proc gnome-shell','cpu_ms_per_tick')}) | "
              f"{r['stream --stream 1000 --proc gnome-shell']['rss_fd_tick5'][1]} |")
