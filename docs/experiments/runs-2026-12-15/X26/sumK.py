"""X26 value checks: INA derivation error (sampler P vs V x I) and fan check (stream vs hwmon).
usage: sumK.py <dir with K_<bin>_sampler.txt, K_<bin>_stream.out>"""
import glob, json, os, re, statistics as st, sys
D = sys.argv[1]
allerr = {"PVI": [], "IVP": []}
for f in sorted(glob.glob(os.path.join(D, "K_*_sampler.txt"))):
    b = re.match(r"K_(\S+)_sampler\.txt", os.path.basename(f))[1]
    fan1, fanmax_all, err = [], [], {"PVI": [], "IVP": []}
    for l in open(f):
        m = re.match(r"\S+ (\w+) P=(\d+) V=(\d+) I=(\d+) fan=([\d,]+)", l)
        if not m:
            continue
        o, p, v, i = m[1], int(m[2]), int(m[3]), int(m[4])
        fans = [int(x) for x in m[5].split(",")]
        fan1.append(fans[0]); fanmax_all.append(max(fans))
        e = (v * i - p) / 1e3  # mW, derived minus read
        err[o].append(e); allerr[o].append((e, p))
    sf, sp, sv, si = [], [], [], []
    for l in open(os.path.join(D, f"K_{b}_stream.out")):
        try:
            pf = json.loads(l)["power_fan"]
        except Exception:
            continue
        sf.append(pf["fan_rpm"]); sp.append(pf["board_power_watts"]); sv.append(pf["board_voltage_v"]); si.append(pf["board_current_a"])
    print(f"{b}: hwmon fan1 {min(fan1)}-{max(fan1)} (all channels max {max(fanmax_all)}, n {len(fan1)});"
          f" stream fan_rpm {min(sf)}-{max(sf)} (n {len(sf)}) -> max match: {max(sf) == max(fanmax_all)}, diff {max(sf) - max(fanmax_all)}")
    print(f"   stream power {st.mean(sp):.3f} W (median {st.median(sp):.3f}), V {st.mean(sv):.3f}, I {st.mean(si):.3f};"
          f" sampler read P median {st.median(x[1] for x in allerr['PVI'] + allerr['IVP']) / 1e6:.3f} W")
for o, v in allerr.items():
    e = [x[0] for x in v]
    rel = [x[0] / (x[1] / 1e3) * 100 for x in v]
    print(f"derived V*I - read P, order {o} (n {len(e)}): mean {st.mean(e):+.1f} mW, median {st.median(e):+.1f},"
          f" |err| median {st.median(abs(x) for x in e):.1f}, p90 {sorted(abs(x) for x in e)[int(0.9 * len(e)) - 1]:.1f},"
          f" max {max(abs(x) for x in e):.1f} mW; relative median {st.median(rel):+.2f} %, max |rel| {max(abs(x) for x in rel):.2f} %")
