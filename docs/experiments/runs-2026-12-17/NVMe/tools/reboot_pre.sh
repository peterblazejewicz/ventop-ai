#!/bin/bash
# NVMe board check 2026-12-17, step 2: clean reboot after the baseline (owner go 2026-12-17).
# ~/AGENTS.md rule 8 checks, board lock, lab-log entry, SMART counters before, then a delayed reboot.
set -uo pipefail
E=~/develop/ventop-ai/exp-2026-12-17; O=$E/runs/reboot; mkdir -p $O
fail() { echo "STOP: $*"; exit 3; }
[ -e ~/develop/.board-lock ] && fail "lock held: $(cat ~/develop/.board-lock)"
others=$(who | grep -v -e ' seat0 ' -e ' tty2 '); [ -z "$others" ] || fail "other sessions: $others"
tmux ls >/dev/null 2>&1 && fail "tmux session open"
p=$(pgrep -a llama; pgrep -af 'ventop|fio ' | grep -v -e pgrep -e reboot_pre); [ -z "$p" ] || fail "jobs: $p"
dk=$(docker ps --format '{{.Names}}' | grep -v '^blink-startup-main-1$'); [ -z "$dk" ] || fail "docker: $dk"
K=$(uname -r); dkms status evdi -k $K | grep -q installed || fail "evdi not installed for $K"
[ -z "$(systemctl --failed --no-legend)" ] || fail "failed units: $(systemctl --failed --no-legend)"
[ "$(timedatectl show -p NTPSynchronized --value)" = yes ] || fail "clock not synchronized"
[ -e /data/cache/fio/ventop-nvme-check.bin ] && fail "test file still there"
sudo -n nvme smart-log /dev/nvme0 > $O/smart_before.txt 2>&1
pc=$(awk -F: '/power_cycles/{gsub(/ /,"",$2);print $2}' $O/smart_before.txt); us=$(awk -F: '/unsafe_shutdowns/{gsub(/ /,"",$2);print $2}' $O/smart_before.txt)
echo "kernel $K link x$(cat /sys/class/nvme/nvme0/device/current_link_width) power_cycles $pc unsafe_shutdowns $us boot $(uptime -s)" | tee $O/before.txt
printf 'who: agent (claude-code, ventop-ai NVMe board check); task: clean reboot to retrain the NVMe PCIe link, then re-run the check; until: %s\n' \
  "$(date -u -d '+30 min' +%Y-%m-%dT%H:%M:%SZ)" > ~/develop/.board-lock
LAB_CTX="ventop-ai NVMe board check 2026-12-17" ~/develop/setup-ubuntu/lab-log "Reboot: NVMe link retrain and check re-run" <<X
What: clean reboot (sudo systemctl reboot) after the baseline NVMe I/O check. Before: kernel $K, NVMe link x$(cat /sys/class/nvme/nvme0/device/current_link_width) of x4 at 16 GT/s, power_cycles $pc, unsafe_shutdowns $us. Rule 8 checks passed (no other session, lock, job or failed unit; only the App Lab default container blink-startup-main-1; evdi installed for $K). Lock ~/develop/.board-lock taken; removed after the post-reboot check.
Why: owner go (2026-12-17) to reboot both boards after the baseline benchmark, to see whether the NVMe PCIe link width changes and how the rates change with it.
Revert: none (reboot)
Ref: MSULTRA D:\develop\ventop-ai\docs\experiments\2026-12-17-nvme-storage.md (item 5)
X
nohup sh -c 'sleep 3; sudo -n systemctl reboot' >/dev/null 2>&1 &
echo "reboot scheduled $(date -Is)"
