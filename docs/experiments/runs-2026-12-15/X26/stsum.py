"""Per-attribute timing of hwmon reads from `strace -f -tt -T -e openat,pread64,read`.
usage: stsum.py <strace file>"""
import re, sys, statistics as st, collections
fdpath = {}
rows = collections.defaultdict(list)
seq = []
for line in open(sys.argv[1]):
    m = re.match(r'(\d+) (\S+) openat\(AT_FDCWD, "([^"]+)".*= (\d+) <([\d.]+)>', line)
    if m:
        fdpath[m[4]] = m[3]
        if "hwmon" in m[3] and not m[3].endswith("name"):
            pass
        continue
    m = re.match(r'(\d+) (\S+) (pread64|read)\((\d+),.*= (-?\d+).*<([\d.]+)>', line)
    if m and m[4] in fdpath and re.search(r"hwmon(0|9)/", fdpath[m[4]]):
        p = fdpath[m[4]].split("/")[-1]
        rows[p].append(float(m[6]) * 1e3)
        seq.append((m[2], p, float(m[6]) * 1e3, m[5]))
print(f"{'attr':14} {'n':>4} {'med ms':>7} {'mean':>7} {'min':>6} {'max':>6}")
for p, v in sorted(rows.items()):
    print(f"{p:14} {len(v):>4} {st.median(v):7.2f} {st.mean(v):7.2f} {min(v):6.2f} {max(v):6.2f}")
if len(sys.argv) > 2:
    for s in seq:
        print(*s)
