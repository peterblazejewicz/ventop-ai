#!/usr/bin/env python3
"""Leak soak for ventop-ai: stream (--proc), MCP stdio and TUI side by side, with light PID churn.

Usage: soak.py <binary> <minutes> <out.jsonl>
Samples RSS (kB), open fds and threads of each ventop-ai process every 60 s.
Load: three ventop-ai processes + 5 short /bin/true per second.
"""
import fcntl, json, os, pty, select, signal, struct, subprocess, sys, termios, threading, time

BIN, MINUTES, OUT = sys.argv[1], float(sys.argv[2]), sys.argv[3]
stop = threading.Event()


def stats(pid):
    try:
        with open(f"/proc/{pid}/status") as f:
            st = {l.split(":")[0]: l.split()[1] for l in f if l.startswith(("VmRSS", "Threads"))}
        return {"rss_kb": int(st["VmRSS"]), "fds": len(os.listdir(f"/proc/{pid}/fd")), "threads": int(st["Threads"])}
    except OSError:
        return None


def cpu_s(pid):
    try:
        with open(f"/proc/{pid}/stat") as f:
            fields = f.read().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
    except OSError:
        return None


stream = subprocess.Popen([BIN, "--stream", "500", "--proc", "gnome-shell,llama", "--summary"],
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
mcp = subprocess.Popen([BIN, "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
tui_pid, tui_fd = pty.fork()
if tui_pid == 0:
    os.environ["TERM"] = "xterm-256color"
    os.execv(BIN, [BIN])
fcntl.ioctl(tui_fd, termios.TIOCSWINSZ, struct.pack("HHHH", 48, 160, 0, 0))


def drain_stream():
    for _ in stream.stdout:
        if stop.is_set():
            break


def drain_tui():
    while not stop.is_set():
        r, _, _ = select.select([tui_fd], [], [], 0.5)
        if r:
            try:
                os.read(tui_fd, 65536)
            except OSError:
                break


def mcp_loop():
    rid = 0
    tools = ["get_ai_diagnostics", "get_telemetry_snapshot"]
    mcp.stdin.write(b'{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"soak","version":"0"}}}\n')
    mcp.stdin.flush(); mcp.stdout.readline()
    while not stop.is_set():
        rid += 1
        req = {"jsonrpc": "2.0", "id": rid, "method": "tools/call", "params": {"name": tools[rid % 2], "arguments": {}}}
        mcp.stdin.write((json.dumps(req) + "\n").encode()); mcp.stdin.flush()
        mcp.stdout.readline()
        stop.wait(2)


def churn():
    while not stop.is_set():
        for _ in range(5):
            subprocess.run(["/bin/true"])
        stop.wait(1)


threads = [threading.Thread(target=f, daemon=True) for f in (drain_stream, drain_tui, mcp_loop, churn)]
for t in threads:
    t.start()
procs = {"stream": stream.pid, "mcp": mcp.pid, "tui": tui_pid}
t0 = time.monotonic()
with open(OUT, "w") as out:
    while time.monotonic() - t0 < MINUTES * 60:
        rec = {"t_min": round((time.monotonic() - t0) / 60, 1)}
        for name, pid in procs.items():
            rec[name] = stats(pid)
            c = cpu_s(pid)
            rec[name] and rec[name].update({"cpu_s": c})
        out.write(json.dumps(rec) + "\n"); out.flush()
        time.sleep(60)
stop.set()
stream.send_signal(signal.SIGINT)
mcp.stdin.close()
os.write(tui_fd, b"q")
for p in (stream, mcp):
    try:
        p.wait(10)
    except subprocess.TimeoutExpired:
        p.kill()
try:
    os.waitpid(tui_pid, 0)
except ChildProcessError:
    pass
print("done", OUT)
