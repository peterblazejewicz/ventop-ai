#!/usr/bin/env python3
"""Summarise edgetop-core profile dumps (EDGETOP_PROF) into per-tick CPU and wall time per section.

Run the binary with the hook on; stderr (or the file named by EDGETOP_PROF) gets one JSON line
per dump, with the totals of the window since the previous dump:

    EDGETOP_PROF=1 EDGETOP_PROF_EVERY=1 ./ventop-ai --stream 1000 --duration 60 >/dev/null 2>prof.ndjson
    python3 profsum.py prof.ndjson [--skip N] [--pid PID]

A tick is a stream snapshot or an MCP request. For each window the per-tick value of a section
is its total / ticks (0 when it did not run in that window), so a section that runs every 15 s
shows a median of 0 and its amortised cost in the mean. With EDGETOP_PROF_EVERY=1 every window
is one tick, and the median is the median tick. `self` is the CPU time of a section minus that
of its direct children. `--skip` drops the first N windows (default 1: the first tick fills the
caches and runs the full /proc sweeps). Lines that are not dumps are ignored.
"""
import argparse
import json
import statistics
from collections import defaultdict


def load(path, pid):
    dumps = []
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            line = line.strip()
            if not line.startswith('{"edgetop_prof"'):
                continue
            try:
                d = json.loads(line)
            except json.JSONDecodeError:
                continue
            if pid is not None and d.get("pid") != pid:
                continue
            if d.get("ticks", 0) > 0:
                dumps.append(d)
    return dumps


def pct(sorted_vals, q):
    return sorted_vals[int(q * (len(sorted_vals) - 1))]


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("file")
    ap.add_argument("--skip", type=int, default=1, help="windows to drop at the start (default 1)")
    ap.add_argument("--pid", type=int, default=None, help="only dumps of this pid")
    args = ap.parse_args()

    dumps = load(args.file, args.pid)
    if len(dumps) > args.skip:
        dumps = dumps[args.skip:]
    if not dumps:
        raise SystemExit("no profile dumps with ticks found")

    paths = sorted({p for d in dumps for p in d["sections"]})
    per_tick = defaultdict(lambda: {"cpu": [], "wall": [], "n": []})
    proc_cpu = []
    tick_wall = []
    ticks_total = 0
    for d in dumps:
        t = d["ticks"]
        ticks_total += t
        proc_cpu.append(d["proc_cpu_us"] / t)
        tick_wall.append(d["wall_us"] / t)
        for p in paths:
            s = d["sections"].get(p, {"n": 0, "cpu_us": 0, "wall_us": 0})
            per_tick[p]["cpu"].append(s["cpu_us"] / t)
            per_tick[p]["wall"].append(s["wall_us"] / t)
            per_tick[p]["n"].append(s["n"] / t)

    def mean(p, k):
        return statistics.mean(per_tick[p][k])

    def children(p):
        depth = p.count("/")
        return [c for c in paths if c.startswith(p + "/") and c.count("/") == depth + 1]

    print(f"{len(dumps)} windows, {ticks_total} ticks (skipped {args.skip} windows)")
    print(f"process CPU per tick: median {statistics.median(proc_cpu):.0f} us, mean {statistics.mean(proc_cpu):.0f} us; "
          f"window wall per tick: mean {statistics.mean(tick_wall) / 1000:.1f} ms")
    top = [p for p in paths if "/" not in p]
    covered = sum(mean(p, "cpu") for p in top)
    print(f"top-level sections cover {covered:.0f} us of {statistics.mean(proc_cpu):.0f} us process CPU per tick (mean)")
    print()
    hdr = f"{'section':44} {'n/tick':>7} {'cpu_med':>8} {'cpu_mean':>9} {'cpu_p90':>8} {'cpu_max':>8} {'self':>8} {'wall_med':>9} {'wall_mean':>9}"
    print(hdr)
    print("-" * len(hdr))

    def show(p):
        cpu = sorted(per_tick[p]["cpu"])
        wall = sorted(per_tick[p]["wall"])
        self_cpu = mean(p, "cpu") - sum(mean(c, "cpu") for c in children(p))
        name = "  " * p.count("/") + p.rsplit("/", 1)[-1]
        print(f"{name:44} {mean(p, 'n'):7.2f} {statistics.median(cpu):8.0f} {statistics.mean(cpu):9.0f} "
              f"{pct(cpu, 0.9):8.0f} {cpu[-1]:8.0f} {self_cpu:8.0f} {statistics.median(wall):9.0f} {statistics.mean(wall):9.0f}")
        for c in sorted(children(p), key=lambda c: -mean(c, "cpu")):
            show(c)

    for p in sorted(top, key=lambda p: -mean(p, "cpu")):
        show(p)
    print("\nunits: microseconds per tick; cpu = thread CPU time, wall = monotonic time")


if __name__ == "__main__":
    main()
