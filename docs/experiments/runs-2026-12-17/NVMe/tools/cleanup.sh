#!/bin/bash
# NVMe board check 2026-12-17: remove the fio test folder and put the original /data/cache/AGENTS.md back.
set -euo pipefail
E=~/develop/ventop-ai/exp-2026-12-17
rm -f /data/cache/fio/ventop-nvme-check.bin
rmdir /data/cache/fio
cp $E/backup/cache-AGENTS.md.orig /data/cache/AGENTS.md
sha256sum -c $E/backup/cache-AGENTS.md.orig.sha256
LAB_CTX="ventop-ai NVMe board check 2026-12-17" ~/develop/setup-ubuntu/lab-log "fio test folder removed" <<'X'
What: the NVMe check runs are done. /data/cache/fio/ removed (the test file was deleted after each run); /data/cache/AGENTS.md put back byte for byte (sha256 checked), so the fio line is gone from its Users list. Nothing of the check is left on /data. lab-df OK.
Why: end of the owner-approved ventop-ai NVMe readings check (2026-12-17).
Revert: n/a
Ref: MSULTRA D:\develop\ventop-ai\docs\experiments\2026-12-17-nvme-storage.md (item 5)
X
ls -la /data/cache; lab-df | grep /data
