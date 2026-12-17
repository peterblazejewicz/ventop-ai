#!/bin/bash
# NVMe board check 2026-12-17: register the fio test folder before the first run (rules in ~/AGENTS.md
# Storage and /data/cache/AGENTS.md: a tool folder under cache/ is listed in the Users list; every change
# is logged with lab-log). The original AGENTS.md is kept in exp-2026-12-17/backup/ and put back by cleanup.sh.
set -euo pipefail
E=~/develop/ventop-ai/exp-2026-12-17
mountpoint -q /data || { echo "STOP: /data not mounted"; exit 3; }
[ "$(timedatectl show -p NTPSynchronized --value)" = yes ] || { echo "STOP: clock not synchronized"; exit 3; }
lab-df >/dev/null || { echo "STOP: lab-df not OK"; exit 3; }
mkdir -p $E/backup
[ -e $E/backup/cache-AGENTS.md.orig ] || cp -p /data/cache/AGENTS.md $E/backup/cache-AGENTS.md.orig
sha256sum /data/cache/AGENTS.md > $E/backup/cache-AGENTS.md.orig.sha256
grep -q '^- none yet (2026-12-16)$' /data/cache/AGENTS.md || { echo "STOP: Users list not as expected"; exit 3; }
sed -i 's|^- none yet (2026-12-16)$|- fio (ventop-ai NVMe board check, ~/develop/ventop-ai/exp-2026-12-17): write + read, one 2 GiB test file in /data/cache/fio/, deleted after each run; folder and this line removed when the check ends (2026-12-17)|' /data/cache/AGENTS.md
LAB_CTX="ventop-ai NVMe board check 2026-12-17" ~/develop/setup-ubuntu/lab-log "fio test folder /data/cache/fio" <<'X'
What: fio writes one 2 GiB test file (direct I/O) in /data/cache/fio/ for the ventop-ai NVMe readings check: sequential write and read bs=1M for 10 s each (the job loops over the 2 GiB file), random read 4k for 20 s. The file is deleted after each run; runs before and after one clean reboot. fio added to the Users list of /data/cache/AGENTS.md (original copy: ~/develop/ventop-ai/exp-2026-12-17/backup/cache-AGENTS.md.orig). lab-df OK before.
Why: owner-approved I/O check of ventop-ai NVMe readings against fio and iostat (2026-12-17).
Revert: rm -rf /data/cache/fio; cp ~/develop/ventop-ai/exp-2026-12-17/backup/cache-AGENTS.md.orig /data/cache/AGENTS.md
Ref: MSULTRA D:\develop\ventop-ai\docs\experiments\2026-12-17-nvme-storage.md (item 5)
X
echo "prep done"; grep -n 'fio' /data/cache/AGENTS.md
