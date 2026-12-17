#!/bin/bash
# Step 0 of the NVMe board check (2026-12-17): PCIe link of the NVMe from sysfs and lspci, drive
# temperature (hwmon), and what the candidate ventop-ai shows (one --stream 1000 tick + --oneshot).
# Read-only. usage: step0_link.sh <outdir>   (prints a summary; raw output goes to <outdir>)
O=${1:-.}; mkdir -p $O
B=~/develop/ventop-ai/exp-2026-12-17/bin/ventop-ai-nvme
D=/sys/class/nvme/nvme0/device
echo "host $(hostname) date $(date -Is) uptime $(cut -d' ' -f1 /proc/uptime)s kernel $(uname -r) boot $(uptime -s)"
for f in current_link_speed current_link_width max_link_speed max_link_width; do printf '%s=%s\n' $f "$(cat $D/$f)"; done
ADDR=$(basename $(readlink -f $D)); RP=$(basename $(dirname $(readlink -f $D)))
echo "nvme pci $ADDR root port $RP"
for f in current_link_speed current_link_width max_link_speed max_link_width; do printf 'rootport %s=%s\n' $f "$(cat /sys/bus/pci/devices/$RP/$f 2>/dev/null)"; done
sudo -n lspci -vv -s $ADDR > $O/lspci_nvme.txt 2>&1; sudo -n lspci -vv -s $RP > $O/lspci_rootport.txt 2>&1
echo "-- lspci nvme"; grep -E 'Non-Volatile|LnkCap:|LnkSta:|LnkCtl2|LnkSta2|UESta|CESta' $O/lspci_nvme.txt
echo "-- lspci root port"; grep -E 'PCI bridge|LnkCap:|LnkSta:|UESta|CESta' $O/lspci_rootport.txt
echo "nvme0n1 queue: max_sectors_kb=$(cat /sys/block/nvme0n1/queue/max_sectors_kb) max_hw_sectors_kb=$(cat /sys/block/nvme0n1/queue/max_hw_sectors_kb)"
echo "-- hwmon temps"
for h in /sys/class/hwmon/hwmon*; do [ "$(cat $h/name)" = nvme ] || continue
  for t in $h/temp*_input; do printf '%s %s=%s\n' "$(cat ${t%_input}_label 2>/dev/null)" ${t##*/} $(cat $t); done; done
echo "-- kernel AER/pcie/nvme lines this boot"
{ sudo -n dmesg; sudo -n journalctl -k -b --no-pager -q; } 2>/dev/null | grep -iE 'aer|pcie.*(error|link)|nvme' | sort -u | tail -30 > $O/kernel_pcie.txt
wc -l < $O/kernel_pcie.txt; grep -icE 'aer|error' $O/kernel_pcie.txt
echo "-- ventop candidate one tick"
timeout 20 $B --stream 1000 --duration 2 > $O/stream_tick.ndjson 2>/dev/null
python3 - $O/stream_tick.ndjson <<'PY'
import json,sys
rows=[json.loads(l) for l in open(sys.argv[1]) if l.startswith('{')]
r=rows[-1]
def find(o,k):
    if isinstance(o,dict):
        for a,b in o.items():
            if a==k: yield b
            yield from find(b,k)
    elif isinstance(o,list):
        for x in o: yield from find(x,k)
st=next(find(r,'storage'))
for d in st.get('drives',[]):
    print('drive',d.get('device'),d.get('kind'),'temp_c',d.get('temp_c'),'pcie_link',json.dumps(d.get('pcie_link')))
diag=json.dumps(r)
import re
print('pcie_link_degraded in tick:', 'pcie_link_degraded' in diag, re.findall(r'pcie_link_degraded_\w+',diag)[:3])
PY
timeout 20 $B --oneshot > $O/oneshot.txt 2>&1
echo "-- oneshot"; grep -iE 'Drive: nvme|PCIe|Temp:.*warn|DEGRADED|Health|link' $O/oneshot.txt | head -12
