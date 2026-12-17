#!/bin/bash
# NVMe board check 2026-12-17, step 1: candidate ventop-ai --stream 1000, iostat -x 1, a /proc/diskstats
# sampler (0.5 s, epoch timestamps) and three fio jobs on one 2 GiB test file in /data/cache/fio/,
# direct I/O, libaio: (a) seq write bs=1M qd16 10 s time_based over the 2 GiB file (first pass creates it),
# (b) seq read bs=1M qd16 10 s, (c) rand read 4k qd32 20 s. 4 s gaps. The test file is deleted at the end.
# usage: bench.sh <outdir>
set -u
O=$1; mkdir -p $O; cd $O
B=~/develop/ventop-ai/exp-2026-12-17/bin/ventop-ai-nvme
F=/data/cache/fio/ventop-nvme-check.bin
mountpoint -q /data || { echo "STOP: /data not mounted"; exit 3; }
pgrep -af 'ventop|llama|fio' | grep -v -e pgrep -e bench.sh > pgrep_before.txt
if [ -s pgrep_before.txt ]; then echo "STOP: other work running:"; cat pgrep_before.txt; exit 3; fi
echo "$(hostname) $(date -Is) load $(cut -d' ' -f1-3 /proc/loadavg)" > info.txt
cat /sys/class/nvme/nvme0/device/current_link_width /sys/class/nvme/nvme0/device/current_link_speed >> info.txt
mkdir -p /data/cache/fio
mark() { echo "$1 $(date +%s.%N)" >> marks.txt; }
: > marks.txt
$B --stream 1000 --duration 120 > ventop.ndjson 2> ventop.err & VP=$!
S_TIME_FORMAT=ISO LC_ALL=C iostat -x -d -t -y 1 nvme0n1 mmcblk0 > iostat.txt & IP=$!
python3 -c '
import time,sys
f=open(sys.argv[1],"w")
while True:
    t=time.time(); s=open("/proc/diskstats").read()
    for l in s.splitlines():
        p=l.split()
        if p[2] in ("nvme0n1","mmcblk0"):
            f.write(f"{t:.3f} {p[2]} {p[3]} {p[5]} {p[7]} {p[9]} {p[12]}\n")
    f.flush(); time.sleep(0.5)
' diskstats.txt & DP=$!
sleep 5
C="--filename=$F --direct=1 --ioengine=libaio --size=2G --output-format=json"
mark a_start; fio --name=seqwrite $C --rw=write --bs=1M --iodepth=16 --time_based --runtime=10 --output=a_seqwrite.json; mark a_end
sleep 4
mark b_start; fio --name=seqread $C --rw=read --bs=1M --iodepth=16 --time_based --runtime=10 --output=b_seqread.json; mark b_end
sleep 4
mark c_start; fio --name=randread $C --rw=randread --bs=4k --iodepth=32 --time_based --runtime=20 --output=c_randread.json; mark c_end
sleep 5
kill $VP $IP $DP; wait 2>/dev/null
ls -l /data/cache/fio/ > testfile_ls.txt
rm -f /data/cache/fio/ventop-nvme-check.bin
ls -la /data/cache/fio/ >> testfile_ls.txt
pgrep -af 'ventop-ai-nvme|iostat|fio ' | grep -v -e pgrep -e bench.sh > pgrep_after.txt
echo "done $(date -Is); leftover procs: $(wc -l < pgrep_after.txt); test file gone: $([ -e $F ] && echo NO || echo yes)"
