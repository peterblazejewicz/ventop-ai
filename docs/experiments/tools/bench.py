#!/usr/bin/env python3
"""Overhead bench for ventop-ai on the board (stdlib only).

Usage: bench.py <binary> <label> [--quick] [--only oneshot,stream,mcp,tui]
Prints one JSON object per measurement line, then a summary JSON line.
Light by design: one ventop-ai process at a time, no load generation.
"""
import fcntl, json, os, pty, select, signal, statistics, struct, subprocess, sys, termios, time

BIN, LABEL = sys.argv[1], sys.argv[2]
QUICK = "--quick" in sys.argv
ONLY = None
if "--only" in sys.argv:
    ONLY = set(sys.argv[sys.argv.index("--only") + 1].split(","))
STREAM_S = 20 if QUICK else 60
TICKS = os.sysconf("SC_CLK_TCK")
out = []


def emit(rec):
    rec["label"] = LABEL
    out.append(rec)
    print(json.dumps(rec), flush=True)


def wait_rusage(pid):
    _, status, ru = os.wait4(pid, 0)
    return status, ru.ru_utime + ru.ru_stime, ru.ru_maxrss


def run_once(args):
    t0 = time.monotonic()
    p = subprocess.Popen([BIN] + args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    data = p.stdout.read()
    _, cpu, maxrss = wait_rusage(p.pid)
    p.returncode = 0
    return time.monotonic() - t0, cpu, maxrss, len(data)


def bench_oneshot():
    for mode in (["--json"], ["--oneshot"]):
        walls, cpus, rss, size = [], [], [], 0
        for _ in range(10):
            w, c, m, n = run_once(mode)
            walls.append(w); cpus.append(c); rss.append(m); size = n
            time.sleep(0.5)
        emit({"test": "oneshot" + mode[0], "wall_ms_med": round(statistics.median(walls) * 1000, 1),
              "wall_ms_max": round(max(walls) * 1000, 1), "cpu_ms_med": round(statistics.median(cpus) * 1000, 1),
              "maxrss_kb": max(rss), "bytes": size})


def proc_rss_fd(pid):
    rss = None
    try:
        with open(f"/proc/{pid}/status") as f:
            for line in f:
                if line.startswith("VmRSS:"):
                    rss = int(line.split()[1])
        fds = len(os.listdir(f"/proc/{pid}/fd"))
    except OSError:
        fds = None
    return rss, fds


def bench_stream():
    cases = [["--stream", "1000"], ["--stream", "200"], ["--stream", "1000", "--proc", "gnome-shell"]]
    for case in cases:
        args = case + ["--duration", str(STREAM_S)]
        t0 = time.monotonic()
        p = subprocess.Popen([BIN] + args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        lines = nbytes = 0
        gaps = []
        last = None
        rss_fd = (None, None)
        for line in p.stdout:
            now = time.monotonic()
            if last is not None:
                gaps.append(now - last)
            last = now
            lines += 1; nbytes += len(line)
            if lines == 5:
                rss_fd = proc_rss_fd(p.pid)
        rss_end = proc_rss_fd(p.pid)
        _, cpu, maxrss = wait_rusage(p.pid)
        wall = time.monotonic() - t0
        emit({"test": "stream " + " ".join(case), "secs": round(wall, 1), "cpu_pct_one_core": round(100 * cpu / wall, 2),
              "cpu_ms_per_tick": round(1000 * cpu / max(lines, 1), 2), "ticks": lines,
              "bytes_per_tick": nbytes // max(lines, 1), "maxrss_kb": maxrss, "rss_fd_tick5": rss_fd,
              "gap_ms_max": round(max(gaps) * 1000, 1) if gaps else None})
        time.sleep(1)


def bench_mcp():
    p = subprocess.Popen([BIN, "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    rid = 0

    def call(method, params=None):
        nonlocal rid
        rid += 1
        req = {"jsonrpc": "2.0", "id": rid, "method": method}
        if params is not None:
            req["params"] = params
        t = time.monotonic()
        p.stdin.write((json.dumps(req) + "\n").encode()); p.stdin.flush()
        line = p.stdout.readline()
        return time.monotonic() - t, line

    t_init, _ = call("initialize", {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "bench", "version": "0"}})
    p.stdin.write(b'{"jsonrpc":"2.0","method":"notifications/initialized"}\n'); p.stdin.flush()
    n = 10 if QUICK else 30
    res = {}
    first = {}
    for tool in ("get_ai_diagnostics", "get_telemetry_snapshot"):
        res[tool] = ([], 0, 0)
    rss0 = proc_rss_fd(p.pid)
    for i in range(n):
        for tool in ("get_ai_diagnostics", "get_telemetry_snapshot"):
            lat, line = call("tools/call", {"name": tool, "arguments": {}})
            text = json.loads(line)["result"]["content"][0]["text"]
            lats, _, _ = res[tool]
            lats.append(lat)
            res[tool] = (lats, len(line), len(text))
            if i == 0:
                first[tool] = text
        time.sleep(1)
    rss1 = proc_rss_fd(p.pid)
    p.stdin.close()
    _, cpu, maxrss = wait_rusage(p.pid)
    for tool, (lats, nline, ntext) in res.items():
        emit({"test": "mcp " + tool, "calls": len(lats), "lat_ms_med": round(statistics.median(lats) * 1000, 2),
              "lat_ms_p90": round(sorted(lats)[int(0.9 * len(lats)) - 1] * 1000, 2), "lat_ms_first": round(lats[0] * 1000, 2),
              "response_bytes": nline, "text_bytes": ntext, "text_bytes_compact": len(json.dumps(json.loads(first[tool]), separators=(",", ":")))})
    emit({"test": "mcp process", "init_ms": round(t_init * 1000, 2), "cpu_ms_total": round(cpu * 1000, 1),
          "maxrss_kb": maxrss, "rss_fd_start": rss0, "rss_fd_end": rss1})


def bench_tui():
    secs = STREAM_S
    pid, fd = pty.fork()
    if pid == 0:
        os.environ["TERM"] = "xterm-256color"
        os.execv(BIN, [BIN])
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 48, 160, 0, 0))
    os.kill(pid, signal.SIGWINCH)
    t0 = time.monotonic(); nbytes = 0; rss_fd = None
    while time.monotonic() - t0 < secs:
        r, _, _ = select.select([fd], [], [], 0.5)
        if r:
            try:
                nbytes += len(os.read(fd, 65536))
            except OSError:
                break
        if rss_fd is None and time.monotonic() - t0 > 5:
            rss_fd = proc_rss_fd(pid)
    rss_end = proc_rss_fd(pid)
    os.write(fd, b"q")
    t1 = time.monotonic()
    while time.monotonic() - t1 < 3:
        r, _, _ = select.select([fd], [], [], 0.2)
        if r:
            try:
                os.read(fd, 65536)
            except OSError:
                break
    _, cpu, maxrss = wait_rusage(pid)
    wall = time.monotonic() - t0
    emit({"test": "tui 160x48", "secs": round(wall, 1), "cpu_pct_one_core": round(100 * cpu / wall, 2),
          "tty_bytes_per_s": int(nbytes / secs), "maxrss_kb": maxrss, "rss_fd_5s": rss_fd, "rss_fd_end": rss_end})


for name, fn in (("oneshot", bench_oneshot), ("stream", bench_stream), ("mcp", bench_mcp), ("tui", bench_tui)):
    if ONLY is None or name in ONLY:
        fn()
