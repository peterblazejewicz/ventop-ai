import json,subprocess
def get(b):
    p=subprocess.Popen([b,"--mcp"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True)
    o={}
    for i,n in enumerate(["get_telemetry_snapshot","get_ai_diagnostics"]):
        p.stdin.write(json.dumps({"jsonrpc":"2.0","id":i,"method":"tools/call","params":{"name":n,"arguments":{}}})+"\n");p.stdin.flush()
        o[n]=json.loads(p.stdout.readline())["result"]["content"][0]["text"]
    p.stdin.close();return o
A=get("../../bin/ventop-ai-051");B=get("../../bin/ventop-ai-b0")
for t in A:
    a=json.loads(A[t]);b=json.loads(B[t])
    print(t,"len",len(A[t]),len(B[t]));print(" top keys 051:",list(a)[:8]);print("   b0:",list(b)[:8])
    print("   sorted-equal top:",sorted(a)==sorted(b),"051 sorted?",list(a)==sorted(a),"b0 sorted?",list(b)==sorted(b))
    def walk(x,y):
        n=0
        if isinstance(x,dict) and isinstance(y,dict):
            if list(x)!=list(y): n+=1
            for k in x:
                if k in y: n+=walk(x[k],y[k])
        elif isinstance(x,list) and isinstance(y,list):
            for u,v in zip(x,y): n+=walk(u,v)
        return n
    def cnt(x):
        return (1+sum(cnt(v) for v in x.values())) if isinstance(x,dict) else (sum(cnt(v) for v in x) if isinstance(x,list) else 0)
    print("   objects with different key order:",walk(a,b),"of",cnt(a),cnt(b))
