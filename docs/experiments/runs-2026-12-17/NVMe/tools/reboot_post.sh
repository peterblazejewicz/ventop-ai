#!/bin/bash
# NVMe board check 2026-12-17, step 2: after the reboot: /data mounted, lab-smoke, SMART counters, lock removed, lab-log.
set -uo pipefail
E=~/develop/ventop-ai/exp-2026-12-17; O=$E/runs/reboot
mountpoint -q /data || { echo "STOP: /data not mounted"; exit 3; }
sudo -n nvme smart-log /dev/nvme0 > $O/smart_after.txt 2>&1
pc=$(awk -F: '/power_cycles/{gsub(/ /,"",$2);print $2}' $O/smart_after.txt); us=$(awk -F: '/unsafe_shutdowns/{gsub(/ /,"",$2);print $2}' $O/smart_after.txt)
~/develop/setup-ubuntu/lab-smoke.sh > $O/lab-smoke.txt 2>&1; sm=$?
lab-df > $O/lab-df.txt 2>&1; df=$?
W=$(cat /sys/class/nvme/nvme0/device/current_link_width)
echo "boot $(uptime -s) kernel $(uname -r) link x$W power_cycles $pc unsafe_shutdowns $us lab-smoke rc $sm lab-df rc $df ntp $(timedatectl show -p NTPSynchronized --value) failed: $(systemctl --failed --no-legend | wc -l)" | tee $O/after.txt
grep -iE 'fail|warn' $O/lab-smoke.txt | head -12
rm -f ~/develop/.board-lock
LAB_CTX="ventop-ai NVMe board check 2026-12-17" ~/develop/setup-ubuntu/lab-log "Reboot done: NVMe link retrain and check re-run" <<X
What: back after the clean reboot (boot $(uptime -s)), kernel $(uname -r). /data mounted. NVMe link now x$W of x4 at $(cat /sys/class/nvme/nvme0/device/current_link_speed). SMART after: power_cycles $pc, unsafe_shutdowns $us (before: see the Reboot entry). lab-smoke exit $sm, lab-df exit $df. Lock removed.
Why: owner go (2026-12-17), ventop-ai NVMe board check.
Revert: n/a
Ref: ~/develop/ventop-ai/exp-2026-12-17/runs/reboot/
X
