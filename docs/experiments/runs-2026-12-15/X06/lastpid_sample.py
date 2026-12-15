# Sample field 5 of /proc/loadavg (last pid) at 1 Hz without forking.
import time, sys, json
n = int(sys.argv[1]) if len(sys.argv) > 1 else 121
t0 = time.monotonic(); out = []
for i in range(n):
    with open("/proc/loadavg") as f:
        out.append(int(f.read().split()[4]))
    time.sleep(max(0, t0 + i + 1 - time.monotonic()))
def stats(step):
    xs = out[::step]; pairs = list(zip(xs, xs[1:]))
    same = sum(1 for a, b in pairs if a == b)
    return len(pairs), same
res = {"samples": out}
for step in (1, 2, 3):
    k, same = stats(step)
    res[f"every_{step}s"] = {"intervals": k, "unchanged": same, "unchanged_pct": round(100 * same / k, 1)}
print(json.dumps({k: v for k, v in res.items() if k != "samples"}))
print("deltas_1s:", [b - a for a, b in zip(out, out[1:])])
json.dump(res, open(sys.argv[2], "w")) if len(sys.argv) > 2 else None
