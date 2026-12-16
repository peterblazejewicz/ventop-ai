import glob, json, os, statistics as st, sys
P = "tick/collect/proc.refresh/proc.prefilter"
for f in sorted(glob.glob(os.path.join(sys.argv[1], "pin_c*_cand.prof"))):
    rc, pf = [], []
    for line in open(f, errors="replace"):
        if not line.startswith('{"edgetop_prof"'): continue
        x = json.loads(line)
        if x.get("ticks", 0) != 1 or x["seq"] == 0: continue
        s = x["sections"]
        rc.append(s.get(P + "/proc.recheck", {}).get("cpu_us", 0))
        pf.append(s.get(P, {}).get("cpu_us", 0))
    big = [v for v in rc if v > 4 * st.median(rc)]
    print(f"{os.path.basename(f):24} recheck median {st.median(rc):5.0f} us, ticks >4x median {len(big):2} (mean {st.mean(big) if big else 0:6.0f} us) | prefilter median {st.median(pf):5.0f} p90 {sorted(pf)[int(.9*len(pf))]:5.0f}")
for f in sorted(glob.glob(os.path.join(sys.argv[1], "pin_c*_base.prof"))):
    pf = []
    for line in open(f, errors="replace"):
        if not line.startswith('{"edgetop_prof"'): continue
        x = json.loads(line)
        if x.get("ticks", 0) != 1 or x["seq"] == 0: continue
        pf.append(x["sections"].get(P, {}).get("cpu_us", 0))
    print(f"{os.path.basename(f):24} prefilter median {st.median(pf):5.0f} p90 {sorted(pf)[int(.9*len(pf))]:5.0f}")
