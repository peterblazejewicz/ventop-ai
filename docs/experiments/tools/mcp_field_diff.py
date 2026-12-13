#!/usr/bin/env python3
"""Field-by-field diff of the MCP snapshot and diagnostics texts of two ventop-ai builds.

Usage: mcp_field_diff.py <base-binary> <new-binary>
Prints fields present in only one build, string fields that differ, and fields whose JSON
text length differs by 3 or more characters (for example f32 printed as f64).
"""
import json, subprocess, sys
def get(b):
    p = subprocess.Popen([b, "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    out = {}
    for i, (m, pr) in enumerate([("tools/call", {"name": "get_telemetry_snapshot", "arguments": {}}),
                                 ("tools/call", {"name": "get_ai_diagnostics", "arguments": {}})]):
        p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": m, "params": pr}) + "\n"); p.stdin.flush()
        out[pr["name"]] = json.loads(json.loads(p.stdout.readline())["result"]["content"][0]["text"])
    p.stdin.close(); return out
def flat(v, pre=""):
    if isinstance(v, dict):
        r = {}
        for k, x in v.items(): r.update(flat(x, f"{pre}.{k}" if pre else k))
        return r
    if isinstance(v, list):
        r = {}
        for i, x in enumerate(v): r.update(flat(x, f"{pre}[{i}]"))
        return r or {pre: "[]"}
    return {pre: v}
a, b = get(sys.argv[1]), get(sys.argv[2])
for t in a:
    fa, fb = flat(a[t]), flat(b[t])
    print("==", t, "only 041:", sorted(set(fa) - set(fb))[:12], "only 050:", sorted(set(fb) - set(fa))[:12])
    for k in sorted(set(fa) & set(fb)):
        if type(fa[k]) != type(fb[k]) or (isinstance(fa[k], str) and fa[k] != fb[k] and "timestamp" not in k):
            print("  ", k, repr(fa[k])[:60], "->", repr(fb[k])[:60])
print("== numeric repr length differences (snapshot)")
fa, fb = flat(a["get_telemetry_snapshot"]), flat(b["get_telemetry_snapshot"])
for k in sorted(fa):
    la, lb = len(json.dumps(fa[k])), len(json.dumps(fb[k]))
    if abs(la - lb) >= 3: print("  ", k, json.dumps(fa[k])[:40], "->", json.dumps(fb[k])[:40])
