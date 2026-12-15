import json
r=[json.loads(l) for l in open("fan_b0.nd")]
v=[x["power_fan"]["fan_rpm"] for x in r]
h=[list(map(int,l.split()[1:])) for l in open("fan_hwmon.txt")]
print("b0 ticks",len(v),"min",min(v),"max",max(v),"distinct",len(set(v)))
print("hwmon samples",len(h),"max per channel",[max(c[i] for c in h) for i in range(5)],"min fan1",min(c[0] for c in h))
print("max over all channels",max(max(c) for c in h))
print("channels 2-5 nonzero samples",sum(1 for c in h for x in c[1:] if x))
