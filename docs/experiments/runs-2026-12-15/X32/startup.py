"""proc.recheck us per tick at seq 1-14 of the s1x30 and x32 runs (x32 one-off kernel-thread
re-checks at 5-9 s after first sight); sum of seq 5-9."""
import glob, json, os, sys
d = sys.argv[1] if len(sys.argv) > 1 else "."
P = "tick/collect/proc.refresh/proc.prefilter/proc.recheck"
print("proc.recheck us per tick at seq 1-14 (x32 one-off kernel-thread re-checks at 5-9 s); sum seq 5-9")
for f in sorted(glob.glob(os.path.join(d, "pin_c*_r*_*.prof"))):
    if f.endswith("_s1.prof"): continue
    v = {}
    for line in open(f, errors="replace"):
        if line.startswith('{"edgetop_prof"'):
            x = json.loads(line)
            if x.get("ticks", 0) == 1 and 1 <= x["seq"] <= 14:
                v[x["seq"]] = x["sections"].get(P, {}).get("cpu_us", 0)
    print(f"{os.path.basename(f):24}", " ".join(f"{v.get(s,0):5d}" for s in range(1, 15)), f"| sum5-9 {sum(v.get(s,0) for s in range(5,10)):6d}")
