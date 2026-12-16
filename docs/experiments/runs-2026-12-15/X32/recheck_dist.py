"""proc.recheck per tick (windows seq >= first): median, ticks of the 5 s user comm re-check
(> 1000 us cpu2-like threshold: > 4x median of s1x30 is not usable for x32, whose median is ~0,
so a burst tick is one above max(4 x median, 800 us)), mean of the other ticks."""
import glob, json, os, statistics as st, sys
d = sys.argv[1]; first = int(sys.argv[2]) if len(sys.argv) > 2 else 15
P = "tick/collect/proc.refresh/proc.prefilter/proc.recheck"
for f in sorted(glob.glob(os.path.join(d, "pin_c*_r*_*.prof"))):
    if f.endswith("_s1.prof"):
        continue
    rc = []
    for line in open(f, errors="replace"):
        if not line.startswith('{"edgetop_prof"'): continue
        x = json.loads(line)
        if x.get("ticks", 0) != 1 or x["seq"] < first: continue
        rc.append(x["sections"].get(P, {}).get("cpu_us", 0))
    thr = 800 if "_c2_" in f else 2500
    big = [v for v in rc if v > thr]; small = [v for v in rc if v <= thr]
    print(f"{os.path.basename(f):24} n {len(rc)} mean {st.mean(rc):6.0f} median {st.median(rc):5.0f} | burst ticks {len(big):2} mean {st.mean(big) if big else 0:6.0f} | other ticks mean {st.mean(small):5.0f} max {max(small):5.0f}")
