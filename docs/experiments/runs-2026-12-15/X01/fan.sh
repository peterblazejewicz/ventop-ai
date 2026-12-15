cd ~/develop/ventop-ai/exp-2026-12-15/runs/X01
../../bin/ventop-ai-b0 --stream 1000 --duration 60 > fan_b0.nd 2>/dev/null &
P=$!
: > fan_hwmon.txt
for i in $(seq 1 60); do echo "$(date +%s) $(cat /sys/class/hwmon/hwmon0/fan{1,2,3,4,5}_input | tr '\n' ' ')" >> fan_hwmon.txt; sleep 1; done
wait $P
python3 - <<'PY'
import json
rows=[json.loads(l) for l in open("fan_b0.nd")]
def find(o,p=""):
    if isinstance(o,dict):
        for k,v in o.items():
            if "fan" in k: print(p+"."+k,v); 
            find(v,p+"."+k)
find(rows[0])
PY
