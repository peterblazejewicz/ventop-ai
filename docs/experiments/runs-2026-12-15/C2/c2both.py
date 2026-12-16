import json, statistics as st
def load(f): return [json.loads(l) for l in open(f) if l.startswith("{")]
TESTS=[("oneshot--json","cpu_ms_med","oneshot json CPU ms"),("stream --stream 1000","cpu_ms_per_tick","stream 1000 ms/tick"),
 ("stream --stream 200","cpu_ms_per_tick","stream 200 ms/tick"),("stream --stream 1000 --proc gnome-shell","cpu_ms_per_tick","--proc ms/tick"),
 ("tui 160x48","cpu_pct_one_core","TUI % core"),("mcp get_telemetry_snapshot","lat_ms_med","unpinned snapshot ms"),
 ("mcp process","cpu_ms_total","unpinned MCP proc CPU ms"),("mcp get_ai_diagnostics","lat_ms_med","unpinned diag ms")]
def get(board,p,lab,test,key):
    d="" if board=="two" else "one/"
    for r in load(f"{d}B_p{p}_{lab}.jsonl"):
        if r.get("test")==test: return r[key]
def fdrss(board,p,lab,test):
    d="" if board=="two" else "one/"
    for r in load(f"{d}B_p{p}_{lab}.jsonl"):
        if r.get("test")==test: return r.get("rss_fd_tick5") or r.get("rss_fd_5s")
means={}
print("| test | board | pass | s2 | b0 | 051 |\n|---|---|---|---|---|---|")
for t,k,n in TESTS:
    for b in("one","two"):
        for p in(1,2):
            v=[get(b,p,l,t,k) for l in("s2","b0","051")]
            print(f"| {n} | {b} | {p} | {v[0]} | {v[1]} | {v[2]} |")
            for l,x in zip(("s2","b0","051"),v): means.setdefault((n,l,b),[]).append(x)
print("\nmeans (per board of 2 passes; both = mean of 4)")
print("| test | s2 one | s2 two | s2 both | b0 both | 051 both | s2-b0 (one/two/both) | s2-051 (one/two/both) |")
print("|---|---|---|---|---|---|---|---|")
for t,k,n in TESTS:
    m={}
    for l in("s2","b0","051"):
        o=st.mean(means[(n,l,"one")]);w=st.mean(means[(n,l,"two")]);m[l]=(o,w,(o+w)/2)
    def dl(a,b): return "/".join(f"{m[a][i]-m[b][i]:+.2f} ({(m[a][i]/m[b][i]-1)*100:+.0f}%)" for i in range(3))
    print(f"| {n} | {m['s2'][0]:.2f} | {m['s2'][1]:.2f} | {m['s2'][2]:.2f} | {m['b0'][2]:.2f} | {m['051'][2]:.2f} | {dl('s2','b0')} | {dl('s2','051')} |")
print("\nfd/rss at tick5 (plain, proc, tui) one then two, s2/b0/051 p1")
for t in("stream --stream 1000","stream --stream 1000 --proc gnome-shell","tui 160x48"):
    for b in("one","two"):
        print(t,b,{l:[fdrss(b,p,l,t) for p in(1,2)] for l in("s2","b0","051")})
print("\nTUI isolated (ventuno-one, 60 s, 3 interleaved)")
for l in("s2","b0"):
    rs=[load(f"one/T_{l}_{i}.jsonl")[-1] for i in(1,2,3)]
    print(l,[r["cpu_pct_one_core"] for r in rs],round(st.mean(r["cpu_pct_one_core"] for r in rs),3),[r["tty_bytes_per_s"] for r in rs],[r["rss_fd_5s"] for r in rs],[r["maxrss_kb"] for r in rs])
print("\nMCP pinned ventuno-one (r1,r2)")
for core in(2,5):
    for key,name in(("mcp get_ai_diagnostics","diag"),("mcp get_telemetry_snapshot","snap"),("mcp process","proc")):
        res={}
        for b in("s1","s2"):
            for r in(1,2):
                for d in load(f"one/M_mcp30_core{core}_{b}_r{r}.jsonl"):
                    if d["test"]==key: res.setdefault(b,[]).append((d.get("lat_ms_med",d.get("cpu_ms_total")),d.get("lat_ms_p90")))
        print(f"cpu{core} {name}",{b:[v[0] for v in vs] for b,vs in res.items()},{b:round(st.mean(v[0] for v in vs),3) for b,vs in res.items()}, {b:[v[1] for v in vs] for b,vs in res.items()} if name=="diag" else "")
