import json, sys, time
tool = sys.argv[1]; n = int(sys.argv[2])
def w(o):
    sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
w({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"prof","version":"0"}}})
w({"jsonrpc":"2.0","method":"notifications/initialized"})
time.sleep(1)
for i in range(n):
    w({"jsonrpc":"2.0","id":i+2,"method":"tools/call","params":{"name":tool,"arguments":{}}})
    time.sleep(1)
