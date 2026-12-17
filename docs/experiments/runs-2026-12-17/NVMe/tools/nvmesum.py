#!/usr/bin/env python3
"""NVMe board check 2026-12-17: ventop-ai storage.drives[] rates vs fio, iostat -x 1 and /proc/diskstats.

usage: nvmesum.py <bench dir> [<bench dir> ...]   (a dir holds marks.txt, ventop.ndjson, iostat.txt,
diskstats.txt, a_seqwrite.json, b_seqread.json, c_randread.json from bench.sh)

Per fio job window [start mark + 0.5 s, end mark] (the 0.5 s skips fio set-up):
- ventop: mean of the per-tick values of the ticks whose whole interval (previous tick emit .. this
  tick emit) lies inside the window ("full-load ticks").
- kernel: /proc/diskstats counters (0.5 s samples, epoch time) interpolated at the first and last
  bound of those same ticks: the reference for exactly ventop's window.
- iostat: mean of the 1 s reports whose interval lies inside the window (report time T is printed
  in whole seconds, so it is taken as [T-1, T+1] to be safe).
- fio: job mean (bw_bytes, iops) over its whole runtime.
MB = 10^6 bytes. Deviation = (ventop - reference) / reference.
"""
import datetime as dt
import json
import os
import statistics as st
import sys

JOBS = [("a", "a_seqwrite.json", "write"), ("b", "b_seqread.json", "read"), ("c", "c_randread.json", "read")]
LEAD = 0.5


def load_marks(d):
    m = {}
    for line in open(os.path.join(d, "marks.txt")):
        k, v = line.split()
        m[k] = float(v)
    return m


def load_ventop(d):
    ticks = []
    for line in open(os.path.join(d, "ventop.ndjson")):
        if not line.startswith("{"):
            continue
        r = json.loads(line)
        drives = {x["device"]: x for x in r["storage"].get("drives", [])}
        ticks.append((r["timestamp_unix_ms"] / 1000.0, drives))
    return ticks


def load_iostat(d):
    out, ts = [], None
    for line in open(os.path.join(d, "iostat.txt")):
        p = line.split()
        if not p:
            continue
        if p[0].startswith("20") and "T" in p[0]:
            ts = dt.datetime.strptime(p[0], "%Y-%m-%dT%H:%M:%S%z").timestamp()
            cur = {}
            out.append((ts, cur))
        elif ts is not None and p[0] in ("nvme0n1", "mmcblk0"):
            # r/s rkB/s ... w/s wkB/s ... %util (last column)
            out[-1][1][p[0]] = {"r_s": float(p[1]), "rMB": float(p[2]) * 1024 / 1e6,
                                "w_s": float(p[7]), "wMB": float(p[8]) * 1024 / 1e6, "util": float(p[-1])}
    return out


def load_diskstats(d):
    s = {}
    for line in open(os.path.join(d, "diskstats.txt")):
        t, dev, rio, rsec, wio, wsec, ticks = line.split()
        s.setdefault(dev, []).append((float(t), int(rio), int(rsec) * 512, int(wio), int(wsec) * 512, int(ticks)))
    return s


def interp(series, t):
    for a, b in zip(series, series[1:]):
        if a[0] <= t <= b[0]:
            f = (t - a[0]) / (b[0] - a[0]) if b[0] > a[0] else 0
            return [a[i] + f * (b[i] - a[i]) for i in range(1, 6)]
    raise ValueError(f"time {t} outside diskstats samples")


def kernel_rates(series, t0, t1):
    a, b = interp(series, t0), interp(series, t1)
    dtt = t1 - t0
    return {"r_s": (b[0] - a[0]) / dtt, "rMB": (b[1] - a[1]) / dtt / 1e6, "w_s": (b[2] - a[2]) / dtt,
            "wMB": (b[3] - a[3]) / dtt / 1e6, "util": (b[4] - a[4]) / dtt / 10.0}


def pct(a, b):
    return f"{(a - b) / b * 100:+.1f}%" if b else "n/a"


def main(d):
    m = load_marks(d)
    tk = load_ventop(d)
    io = load_iostat(d)
    ds = load_diskstats(d)
    host = open(os.path.join(d, "info.txt")).read().split()[0]
    print(f"\n### {host} ({d})")
    rows = []
    for key, fname, rw in JOBS:
        f = json.load(open(os.path.join(d, fname)))
        job = f["jobs"][0][rw]
        fio = {"MB": job["bw_bytes"] / 1e6, "iops": job["iops"], "runtime_s": job["runtime"] / 1000}
        jo = f["jobs"][0]["job options"]
        engine = jo.get("ioengine")
        # The block layer splits a 1 MiB fio I/O into max_sectors_kb (128 KiB) requests: kernel, iostat
        # and ventop count requests, fio counts its own I/Os. Scale fio IOPS by bs / 128 KiB to compare.
        bs = 1048576 if jo.get("bs") == "1M" else 4096
        split = max(1, bs // (128 * 1024))
        fio["iops"] *= split
        s, e = m[key + "_start"] + LEAD, m[key + "_end"]
        full = [(tk[i - 1][0], tk[i][0], tk[i][1]) for i in range(1, len(tk)) if tk[i - 1][0] >= s and tk[i][0] <= e]
        n = len(full)
        dev = "nvme0n1"
        mbk = "read_bytes_per_sec" if rw == "read" else "write_bytes_per_sec"
        iok = "read_iops" if rw == "read" else "write_iops"
        v_mb = st.mean(x[2][dev][mbk] for x in full) / 1e6
        v_io = st.mean(x[2][dev][iok] for x in full)
        v_ut = st.mean(x[2][dev]["util_pct"] for x in full)
        # other direction on nvme (should be ~0) and the eMMC (device separation)
        other = "write_bytes_per_sec" if rw == "read" else "read_bytes_per_sec"
        v_other = max(x[2][dev][other] for x in full) / 1e6
        emmc = max(max(x[2]["mmcblk0"]["read_bytes_per_sec"], x[2]["mmcblk0"]["write_bytes_per_sec"]) for x in full) / 1e6
        emmc_ut = max(x[2]["mmcblk0"]["util_pct"] for x in full)
        k = kernel_rates(ds[dev], full[0][0], full[-1][1])
        kk = "rMB" if rw == "read" else "wMB"
        ks = "r_s" if rw == "read" else "w_s"
        iw = [r for t, r in io if t - 1 >= s and t + 1 <= e]
        i_mb = st.mean(r[dev][kk] for r in iw)
        i_io = st.mean(r[dev][ks] for r in iw)
        i_ut = st.mean(r[dev]["util"] for r in iw)
        i_emmc = max(max(r["mmcblk0"]["rMB"], r["mmcblk0"]["wMB"]) for r in iw)
        rows.append((key, fname[2:-5], n, len(iw), v_mb, v_io, v_ut, k[kk], k[ks], k["util"], i_mb, i_io, i_ut,
                     fio["MB"], fio["iops"], fio["runtime_s"], v_other, emmc, emmc_ut, i_emmc))
        per_tick = ", ".join(f"{x[2][dev][mbk] / 1e6:.0f}" for x in full)
        print(f"{key} {fname[2:-5]}: ventop per-tick MB/s [{per_tick}]")
    print("\n| Job | ticks / iostat reports | ventop MB/s | kernel MB/s | iostat MB/s | fio MB/s | ventop IOPS | kernel IOPS | iostat IOPS | fio IOPS (x8 for bs=1M) | ventop util % | kernel util % | iostat %util | ventop vs kernel (MB/s, IOPS) | ventop vs iostat (MB/s, IOPS) | ventop vs fio (MB/s, IOPS) |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for r in rows:
        (key, name, n, ni, v_mb, v_io, v_ut, k_mb, k_io, k_ut, i_mb, i_io, i_ut, f_mb, f_io, f_rt, *_x) = r
        print(f"| {key} {name} | {n} / {ni} | {v_mb:.0f} | {k_mb:.0f} | {i_mb:.0f} | {f_mb:.0f} | {v_io:.0f} | {k_io:.0f} | {i_io:.0f} | {f_io:.0f} | "
              f"{v_ut:.1f} | {k_ut:.1f} | {i_ut:.1f} | {pct(v_mb, k_mb)}, {pct(v_io, k_io)} | {pct(v_mb, i_mb)}, {pct(v_io, i_io)} | {pct(v_mb, f_mb)}, {pct(v_io, f_io)} |")
    print("\nSeparation (max over the full-load ticks): nvme other direction MB/s, eMMC max(r,w) MB/s ventop / iostat, eMMC util % ventop")
    for r in rows:
        print(f"  {r[0]} {r[1]}: nvme other dir {r[16]:.2f} MB/s | eMMC ventop {r[17]:.3f} MB/s, iostat {r[19]:.3f} MB/s | eMMC util {r[18]:.1f}%")
    # NVMe temperature as ventop shows it, and when the shown value changed
    temps = [(t, d["nvme0n1"].get("temp_c")) for t, d in tk]
    ch = [temps[0]] + [b for a, b in zip(temps, temps[1:]) if b[1] != a[1]]
    gaps = [b[0] - a[0] for a, b in zip(ch, ch[1:])]
    t0 = temps[0][0]
    print(f"\nNVMe temp_c (ventop): first {temps[0][1]}, max {max(x[1] for x in temps)}, last {temps[-1][1]}; "
          f"{len(temps)} ticks, value changes at +s: " + ", ".join(f"{c[0] - t0:.0f}:{c[1]}" for c in ch)
          + (f"; min gap between changes {min(gaps):.1f} s" if gaps else ""))
    print("windows (s from first tick): " + ", ".join(f"{k} {m[k + '_start'] - t0:.0f}-{m[k + '_end'] - t0:.0f}" for k, _, _ in JOBS))
    print("fio runtime s: " + ", ".join(f"{r[0]} {r[15]:.1f}" for r in rows) + f"; ioengine {engine}")


for d in sys.argv[1:]:
    main(d)
