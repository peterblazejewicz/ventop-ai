#!/usr/bin/env python3
"""X12 byte and reuse checks of two builds (one process at a time).

Usage: x12bytes.py <base-binary> <new-binary> <out-dir>
1. stdio: raw response bytes of the deterministic requests (initialize, ping, tools/list,
   resources/list, get_hardware_schema tool, schema resource, unknown tool/method, parse error)
   are written to <out-dir>/stdio_<label>.bin and compared byte for byte.
2. stdio and HTTP: diag then snapshot back to back, and again after 1 s: snapshot
   timestamp_unix_ms of the two texts (equal = one snapshot reused), and the key sets.
"""
import json, os, socket, subprocess, sys, time

BASE, NEW, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
os.makedirs(OUT, exist_ok=True)
DET = [
    {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "b", "version": "0"}}},
    {"jsonrpc": "2.0", "id": "s", "method": "ping"},
    {"jsonrpc": "2.0", "id": 3, "method": "tools/list"},
    {"jsonrpc": "2.0", "id": 4, "method": "resources/list"},
    {"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "get_hardware_schema", "arguments": {}}},
    {"jsonrpc": "2.0", "id": 6, "method": "resources/read", "params": {"uri": "ventop://telemetry/schema"}},
    {"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "nope", "arguments": {}}},
    {"jsonrpc": "2.0", "id": 8, "method": "nope"},
]
D = {"name": "get_ai_diagnostics", "arguments": {}}
S = {"name": "get_telemetry_snapshot", "arguments": {}}


def stdio(binary, label):
    p = subprocess.Popen([binary, "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    raw = b""
    for req in DET:
        p.stdin.write((json.dumps(req) + "\n").encode()); p.stdin.flush()
        raw += p.stdout.readline()
    p.stdin.write(b"{not json\n"); p.stdin.flush()
    raw += p.stdout.readline()
    open(os.path.join(OUT, f"stdio_{label}.bin"), "wb").write(raw)
    texts = []
    for params, pause in ((D, 0), (S, 0), (D, 1.0), (S, 0)):
        time.sleep(pause)
        p.stdin.write((json.dumps({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": params}) + "\n").encode()); p.stdin.flush()
        texts.append(json.loads(json.loads(p.stdout.readline())["result"]["content"][0]["text"]))
    p.stdin.close(); p.wait()
    return raw, texts


def http(binary, port):
    srv = subprocess.Popen([binary, "--mcp-listen", f"127.0.0.1:{port}"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        time.sleep(0.7)
        texts = []
        for params, pause in ((D, 0), (S, 0), (D, 1.0), (S, 0)):
            time.sleep(pause)
            body = json.dumps({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": params}).encode()
            s = socket.create_connection(("127.0.0.1", port), timeout=5)
            s.sendall(b"POST /mcp HTTP/1.1\r\nHost: x\r\nContent-Length: %d\r\n\r\n" % len(body) + body)
            resp = b""
            while True:
                chunk = s.recv(65536)
                if not chunk:
                    break
                resp += chunk
            s.close()
            texts.append(json.loads(json.loads(resp.split(b"\r\n\r\n", 1)[1])["result"]["content"][0]["text"]))
        return texts
    finally:
        srv.terminate(); srv.wait()


def ts(texts):
    return [t["timestamp_unix_ms"] for t in texts]


res = {}
for label, b, port in (("base", BASE, 18771), ("new", NEW, 18772)):
    raw, st = stdio(b, label)
    ht = http(b, port)
    res[label] = (raw, st, ht)
    print(f"{label}: stdio diag/snap/+1s diag/snap timestamp_unix_ms {ts(st)}; http {ts(ht)}")
    for name, t in (("stdio", st), ("http", ht)):
        print(f"  {name}: pair1 same snapshot: {t[0]['timestamp_unix_ms'] == t[1]['timestamp_unix_ms']}, "
              f"pair2 same: {t[2]['timestamp_unix_ms'] == t[3]['timestamp_unix_ms']}, "
              f"pair1 vs pair2 differ: {t[0]['timestamp_unix_ms'] != t[2]['timestamp_unix_ms']}")
rb, rn = res["base"][0], res["new"][0]
print(f"deterministic stdio responses: base {len(rb)} B, new {len(rn)} B, byte-identical: {rb == rn}")
if rb != rn:
    for i, (a, c) in enumerate(zip(rb.split(b"\n"), rn.split(b"\n"))):
        if a != c:
            print(f"  line {i} differs: {a[:120]!r} vs {c[:120]!r}")
for i, name in ((0, "diag"), (1, "snapshot")):
    kb = sorted(res["base"][1][i]); kn = sorted(res["new"][1][i])
    print(f"{name} text keys equal: {kb == kn}")
