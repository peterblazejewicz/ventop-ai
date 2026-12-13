#!/usr/bin/env python3
"""--summary memory soak: run several ventop-ai builds side by side and sample their RSS.

Usage: summary_soak.py <minutes> <out-prefix> [--interval MS] [--marker-every MIN] [--proc PAT]
                       <label>=<binary> [<label>=<binary> ...]

Each build runs `--stream <interval> --summary --proc <pat> --mark-file /tmp/summary-soak-<label>.mark`.
With --marker-every N, a marker is written to every build's mark file at the start and then every
N minutes (the same moment for all builds); without it no marker is written.
NDJSON lines are read and dropped; the summary report printed at the end (after SIGINT) is kept.
Writes <out-prefix>.jsonl (one line per minute: rss_kb, fds, threads, cpu_s per build) and
<out-prefix>-<label>.report.txt.
"""
import json, os, signal, subprocess, sys, threading, time

args = sys.argv[1:]
MINUTES, PREFIX = float(args[0]), args[1]
rest = args[2:]
opts = {"--interval": "500", "--marker-every": None, "--proc": "gnome-shell"}
builds = []
i = 0
while i < len(rest):
    if rest[i] in opts:
        opts[rest[i]] = rest[i + 1]
        i += 2
    else:
        label, binary = rest[i].split("=", 1)
        builds.append((label, binary))
        i += 1
TICKS = os.sysconf("SC_CLK_TCK")


def stats(pid):
    out = {}
    with open(f"/proc/{pid}/status") as f:
        for line in f:
            if line.startswith(("VmRSS:", "Threads:")):
                k, v = line.split(":", 1)
                out["rss_kb" if k == "VmRSS" else "threads"] = int(v.split()[0])
    out["fds"] = len(os.listdir(f"/proc/{pid}/fd"))
    with open(f"/proc/{pid}/stat") as f:
        fields = f.read().rsplit(")", 1)[1].split()
    out["cpu_s"] = round((int(fields[11]) + int(fields[12])) / TICKS, 2)
    return out


procs, reports, readers = {}, {}, []
for label, binary in builds:
    mark = f"/tmp/summary-soak-{label}.mark"
    open(mark, "w").close()
    p = subprocess.Popen([binary, "--stream", opts["--interval"], "--summary", "--proc", opts["--proc"],
                          "--mark-file", mark], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                         stdin=subprocess.DEVNULL, text=True)
    procs[label] = (p, mark)
    reports[label] = []

    def drain(p=p, keep=reports[label]):
        for line in p.stdout:
            if not line.startswith("{"):
                keep.append(line)
    t = threading.Thread(target=drain, daemon=True)
    t.start()
    readers.append(t)


def write_markers(n):
    for label, (p, mark) in procs.items():
        with open(mark, "w") as f:
            f.write(f"phase_{n}\n")


start = time.time()
every = float(opts["--marker-every"]) if opts["--marker-every"] else None
next_marker, marker_n = (start, 0) if every else (None, 0)
with open(PREFIX + ".jsonl", "w") as out:
    minute = 0
    while True:
        now = time.time()
        if next_marker is not None and now >= next_marker:
            write_markers(marker_n)
            marker_n += 1
            next_marker += every * 60
        if now >= start + minute * 60:
            rec = {"t_min": minute, "markers": marker_n}
            for label, (p, _) in procs.items():
                rec[label] = stats(p.pid) if p.poll() is None else {"exited": p.returncode}
            out.write(json.dumps(rec) + "\n")
            out.flush()
            minute += 1
        if now >= start + MINUTES * 60:
            break
        time.sleep(1)

for label, (p, mark) in procs.items():
    p.send_signal(signal.SIGINT)
for label, (p, mark) in procs.items():
    p.wait(30)
    os.remove(mark)
for t in readers:
    t.join(10)
for label in procs:
    with open(f"{PREFIX}-{label}.report.txt", "w") as f:
        f.write("".join(reports[label]))
print("done", PREFIX)
