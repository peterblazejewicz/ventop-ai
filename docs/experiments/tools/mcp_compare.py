#!/usr/bin/env python3
"""Compare the MCP stdio answers of two ventop-ai builds.

Usage: mcp_compare.py <base-binary> <new-binary> [rounds]
For each request prints, per build: top-level keys of the result (or of the tool's JSON text),
text size in bytes and the median response time over `rounds` calls (1 s apart).
"""
import json, statistics, subprocess, sys, time

BASE, NEW = sys.argv[1], sys.argv[2]
ROUNDS = int(sys.argv[3]) if len(sys.argv) > 3 else 5
REQUESTS = [
    ("initialize", {"protocolVersion": "2024-11-05", "capabilities": {},
                    "clientInfo": {"name": "cmp", "version": "0"}}),
    ("tools/list", {}),
    ("resources/list", {}),
    ("tools/call", {"name": "get_ai_diagnostics", "arguments": {}}),
    ("tools/call", {"name": "get_telemetry_snapshot", "arguments": {}}),
    ("tools/call", {"name": "get_telemetry_snapshot", "arguments": {"include_raw_thermals": True}}),
    ("tools/call", {"name": "get_hardware_schema", "arguments": {}}),
    ("resources/read", {"uri": "ventop://diagnostics/live"}),
    ("resources/read", {"uri": "ventop://telemetry/snapshot"}),
]


def label(method, params):
    extra = params.get("name") or params.get("uri") or ""
    if params.get("arguments"):
        extra += " " + json.dumps(params["arguments"], separators=(",", ":"))
    return f"{method} {extra}".strip()


def shape(resp):
    res = resp.get("result", {})
    text = None
    if "content" in res:
        text = res["content"][0].get("text")
    elif "contents" in res:
        text = res["contents"][0].get("text")
    if text is not None:
        try:
            body = json.loads(text)
            keys = sorted(body) if isinstance(body, dict) else type(body).__name__
        except ValueError:
            keys = "text"
        return keys, len(text.encode())
    return sorted(res), len(json.dumps(res).encode())


def run(binary):
    p = subprocess.Popen([binary, "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.DEVNULL, text=True)
    out, rid = {}, 0
    for method, params in REQUESTS:
        lat, last = [], None
        for _ in range(ROUNDS if method == "tools/call" or method == "resources/read" else 1):
            rid += 1
            t0 = time.perf_counter()
            p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": rid, "method": method,
                                      "params": params}) + "\n")
            p.stdin.flush()
            last = json.loads(p.stdout.readline())
            lat.append((time.perf_counter() - t0) * 1000)
            time.sleep(1 if ROUNDS > 1 else 0)
        out[label(method, params)] = (shape(last), round(statistics.median(lat), 1), last)
    p.stdin.close()
    p.wait(5)
    return out


a, b = run(BASE), run(NEW)
for k in a:
    (ka, sa), la, ra = a[k]
    (kb, sb), lb, rb = b[k]
    print(f"== {k}")
    print(f"   size {sa} -> {sb} B   median {la} -> {lb} ms")
    if ka != kb:
        print(f"   keys base: {ka}")
        print(f"   keys new : {kb}")
    if k == "tools/list":
        ta = {t['name']: t for t in ra['result']['tools']}
        tb = {t['name']: t for t in rb['result']['tools']}
        print(f"   tools base={sorted(ta)} new={sorted(tb)}")
        for n in ta.keys() & tb.keys():
            if ta[n] != tb[n]:
                print(f"   tool {n} definition differs")
