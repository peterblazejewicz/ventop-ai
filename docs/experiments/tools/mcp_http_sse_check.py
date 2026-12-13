#!/usr/bin/env python3
"""Does a JSON-RPC POST get an answer while an SSE client is connected? (HTTP MCP mode, 127.0.0.1 only)

Usage: mcp_http_sse_check.py <binary> [port]
"""
import json, socket, subprocess, sys, time

BIN = sys.argv[1]
PORT = int(sys.argv[2]) if len(sys.argv) > 2 else 18765
srv = subprocess.Popen([BIN, "--mcp-listen", f"127.0.0.1:{PORT}", "--stream", "1000"],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
try:
    time.sleep(0.5)

    def sse_open():
        s = socket.create_connection(("127.0.0.1", PORT), timeout=5)
        s.sendall(b"GET /sse HTTP/1.1\r\nHost: x\r\n\r\n")
        head = s.recv(4096)
        return s, head.split(b"\r\n", 1)[0].decode()

    def post(timeout):
        body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                           "params": {"name": "get_ai_diagnostics", "arguments": {}}}).encode()
        t = time.monotonic()
        try:
            s = socket.create_connection(("127.0.0.1", PORT), timeout=timeout)
            s.sendall(b"POST /mcp HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: "
                      + str(len(body)).encode() + b"\r\n\r\n" + body)
            data = b""
            while True:
                chunk = s.recv(65536)
                if not chunk:
                    break
                data += chunk
            s.close()
            ok = b'"result"' in data
            return ok, round((time.monotonic() - t) * 1000, 1)
        except OSError as e:
            return False, f"{type(e).__name__} after {round((time.monotonic() - t) * 1000)} ms"

    print("post, no SSE client:", post(5))
    s1, st1 = sse_open()
    print("SSE 1:", st1)
    print("post, 1 SSE client:", post(5))
    extra = []
    for i in range(4):
        try:
            s, st = sse_open()
            extra.append(s)
            print(f"SSE {i + 2}:", st)
        except OSError as e:
            print(f"SSE {i + 2}:", type(e).__name__)
    for s in [s1] + extra:
        s.close()
    time.sleep(1.5)
    print("post, after SSE clients closed:", post(5))
    with open(f"/proc/{srv.pid}/status") as f:
        th = [l.split()[1] for l in f if l.startswith("Threads:")][0]
    print("server threads after close:", th)
finally:
    srv.terminate()
    srv.wait(5)
