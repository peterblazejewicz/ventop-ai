# NVMe data drive support (2026-12-17)

Branch `feat/nvme-storage` from `c00287a` (0.6.0, unpushed).

## Review: what ventop-ai 0.6.0 shows

Both boards now have the built-in eMMC (`mmcblk0`, `/` on `mmcblk0p71`, also `/boot/efi` p69 and
`/var/persist` p70) and a 500 GB Viper VP4000M NVMe (`nvme0n1`, ext4 `nvme0n1p1` at `/data`).

- `src/hardware/storage.rs` picks one "primary" device from the list `mmcblk0, nvme0n1, sda, vda`;
  the first one that exists wins, so on these boards it is always `mmcblk0`. Capacity, `statvfs`
  and I/O rates cover that device and `/` only. `nvme0n1` and `/data` are not read at all.
- TUI: one line, hard-labelled `eMMC Disk`. `--oneshot`: one drive. MCP/stream JSON: the flat
  `storage.*` fields of the primary device. Diagnostics: rootfs usage and primary util only.
- NVMe temperature (hwmon `nvme`, `Composite` + 2 sensors, max 89.85 C, crit 94.85 C) is not shown.
  edgetop-core `thermal_view` has an NVMe zone, but ventop-ai does not feed it.
- Verdict: NVMe is not supported. Nothing about the NVMe is presented, so there is nothing to
  benchmark yet. The new readings get a board check (below) once they exist.

Probe facts (read-only, ventuno-one, 2026-12-17):
- `hwmon temp*_input` of the NVMe: 7.8-9.0 ms per read (the drive answers an admin command).
  `/sys/block/*/stat` and `/proc/mounts`: well under 1 ms (python, including open).
- PCIe link: ventuno-one `current_link_width` 1 of `max_link_width` 4 at 16 GT/s; ventuno-two 4 of 4.
  The 2026-12-16 KB finding recorded x4 on both: ventuno-one's link has trained down since.
- `/dev/nvme0` is root-only, so SMART health (percentage used, media errors) is out of reach for an
  unprivileged monitor; sysfs gives model, firmware, link and hwmon temperatures.

## User decisions (2026-12-17)

- Board I/O check may write a 2 GiB test file to `/data` on each board, deleted right after.
- NVMe temperature read every 10 s, cached (not on every tick).
- Work on `feat/nvme-storage` from `c00287a`.

## Plan (vertical slices, each built, tested and committed on its own)

1. **Drives in the data model.** `storage.drives[]`: one entry per built-in block device
   (`mmcblk*` without boot/rpmb, `nvme*n*`, non-removable `sd*`, `vd*`): device, kind
   (`emmc`/`sd`/`nvme`/`disk`), model, capacity, mounted filesystems from `/proc/mounts` (mount
   point, partition, fs type, total/used/available/used %; `statvfs` cached 2 s; mounts re-read
   every 5 s so a late `/data` mount shows up), read/write bytes/s, IOPS, util %. Existing flat
   `storage.*` fields stay unchanged (backward compatible for MCP/stream consumers).
2. **NVMe health facts.** Composite temperature (10 s cache), warning/critical limits, PCIe link
   current vs max (speed, width), firmware. Diagnostics: per-mount usage warnings (85 %/95 %),
   NVMe temperature near its limit, PCIe link below its maximum.
3. **TUI.** One line per drive in the Memory & Storage panel, label from the kind (`eMMC`, `NVMe`),
   main mount, used/total, R/W MB/s, NVMe temperature; layouts for narrow widths.
4. **Agent text.** `--oneshot` lists every drive; MCP schema and `get_hardware_schema` describe
   `storage.drives[]` (and fix the stale `storage.primary_disk` entry); `--summary` disk rates sum
   all drives.
5. **Board check.** Step 0, before any I/O test (user request 2026-12-17): read the PCIe link on
   each board from sysfs (`current_link_speed/width`, `max_link_speed/width`) and `lspci -vv`
   (`LnkCap`/`LnkSta`, with `sudo -n` if needed), and check that ventop-ai's `pcie_link` and the
   `pcie_link_degraded_*` diagnosis agree with them. ventuno-one ran at x1 of x4 on 2026-12-17
   (ventuno-two x4): its fio rates are judged against the x1 link, not against ventuno-two, so a
   slower board is not mistaken for a ventop-ai error. If the owner reseats the drive or does a clean
   power cycle first, step 0 is repeated and the new link is recorded (KB finding either way).
   Correctness: drives and mounts vs `df -B1`, `/sys/block/*/size`, hwmon, link
   sysfs; rates vs `iostat -x 1` and `fio` during a 2 GiB direct-I/O write and read on `/data`
   (deleted after). Cost: pinned profile 60 s `--stream 1000`, cpu2 and cpu5, 0.6.0 vs candidate,
   2 rounds; budget about +0.15 ms per tick on cpu2 (one more `stat` read, one more `statvfs`
   every 2 s, `/proc/mounts` every 5 s, NVMe temperature every 10 s).

edgetop-core: no change needed for slices 1-5 (storage lives in ventop-ai; `SummarySample` keeps
its three disk fields).

## Log
- Slice 1 (`storage.drives[]`): fmt, clippy, tests 92 + 7 + 6 pass. ventuno-one: drives `mmcblk0` (emmc, `0WM20F`; `/`, `/boot/efi`, `/var/persist`) and `nvme0n1` (nvme, `Viper VP4000M 500GB`; `/data`); every mount total/used/available equal to `df -B1`.
- Slice 2 (NVMe health + diagnostics): tests 96 + 7 + 6 pass. ventuno-one: temp 41.9 C (sysfs 41850), link 16.0 GT/s x1 of x4 -> `pcie_link_degraded_nvme0n1`, health elevated; ventuno-two: 51.9 C (sysfs 51850), x4 of x4, nominal. Firmware SVN27440, limits 89.85 / 94.85 C on both.
- Slice 3 (TUI): tests 98 + 7 + 6 pass. tmux capture on the boards: 160 cols `NVMe Disk : /data 0.0/457.4GB (0%) 42C PCIe x1/4 | R:0.0 W:0.0MB/s (Util:0%)` (ventuno-one); 110 cols `NVMe Disk : /data 0%/457G 52C | R:0 W:0M/s` (ventuno-two). The middle grid grows by one row per extra drive (at most 2); at 132 cols the util tail is cut, same as the existing eMMC line.
- Slice 4 (agent text): tests 98 + 7 + 6 pass. `--oneshot` on ventuno-one lists `Other Mounts: /boot/efi ..., /var/persist ...` and `Drive: nvme0n1 (NVMe, Viper VP4000M 500GB, fw SVN27440) ... Mounts: /data 0.0 / 457.4 GB`, `Temp: 41.9°C (warn 90°C) | PCIe: 16.0 GT/s x1 of 16.0 GT/s x4 (DEGRADED)`; health ELEVATED with the link recommendation.
- Slice 5 (board check, item 5), part 1: before the reboot (2026-12-17 18:10-18:14 local). Binaries checked by sha256: candidate `ventop-ai-nvme` `a4d77a04…b1ec`, base `ventop-ai-s6` `cf05cc70…970f`. Raw output, scripts and summaries: `runs-2026-12-17/NVMe/` (`tools/step0_link.sh`, `tools/bench.sh`, `tools/nvmesum.py`; `pre-reboot/<board>/{step0,bench}`, `pre-reboot/summary.txt`). On the boards: one 2 GiB test file `/data/cache/fio/ventop-nvme-check.bin` (fio listed in the Users list of `/data/cache/AGENTS.md`, `lab-log` entry "fio test folder /data/cache/fio" in `~/README.txt`), deleted at the end of each run.
  - Step 0 (PCIe link), before the reboot. ventop-ai agrees with sysfs and lspci on both boards:

    | Board | sysfs current / max | lspci LnkCap -> LnkSta (drive) | root port 0001:00:00.0 LnkSta | ventop `pcie_link` | `pcie_link_degraded_nvme0n1` | Temp idle (hwmon / ventop) |
    | --- | --- | --- | --- | --- | --- | --- |
    | ventuno-one (boot 07:00) | 16.0 GT/s x1 / 16.0 GT/s x4 | 16GT/s x4 -> 16GT/s x1 (downgraded) | 16GT/s x1 | 16.0 GT/s x1 of x4, degraded true | yes (health ELEVATED, reseat advice) | 40.85 C / 41.9 then 40.9 C |
    | ventuno-two (boot 07:02) | 16.0 GT/s x4 / 16.0 GT/s x4 | 16GT/s x4 -> 16GT/s x4 | 16GT/s x4 | 16.0 GT/s x4 of x4, degraded false | no (NOMINAL) | 50.85 C / 50.9 C |

    ventuno-one's boot log says `qcom-pcie 1c10000.pci: PCIe Gen.4 x1 link up`: the link trained at x1 at boot, not later. Its AER lines this boot (16 s after boot: correctable and one uncorrectable non-fatal, "device recovery failed" for ath11k and xhci) are on PCIe domain 0000 (Wi-Fi and USB switch), not on the NVMe domain 0001; the NVMe UESta/CESta are clean on both boards. NVMe queue `max_sectors_kb` 128 on both.
  - Step 1 (rates), fio 3.36, libaio, `--direct=1`, one 2 GiB file: (a) seq write bs=1M qd16 10 s time-based (loops over the 2 GiB file), (b) seq read bs=1M qd16 10 s, (c) rand read 4k qd32 20 s, 4 s gaps. ventop = mean of the candidate's `storage.drives[nvme0n1]` per-tick values over the full-load ticks (whole tick interval inside the fio window, first 0.5 s skipped); kernel = `/proc/diskstats` (0.5 s samples) over exactly those ticks; iostat = `iostat -x -d -t -y 1` reports inside the window; fio = job mean. MB = 10^6 B. fio counts 1 MiB I/Os, the block layer splits them into 128 KiB requests, so fio IOPS are shown x8 for the bs=1M jobs.

    | Board | Job | ticks / iostat rows | MB/s ventop / kernel / iostat / fio | IOPS ventop / kernel / iostat / fio | util % ventop / kernel / iostat | ventop vs kernel | ventop vs iostat | ventop vs fio |
    | --- | --- | --- | --- | --- | --- | --- | --- | --- |
    | ventuno-one (x1) | a seq write | 9 / 8 | 1526 / 1526 / 1525 / 1525 | 11645 / 11646 / 11635 / 11634 | 80.8 / 80.7 / 80.4 | -0.0 % | +0.1 % | +0.1 % |
    | ventuno-one (x1) | b seq read | 9 / 8 | 1691 / 1686 / 1690 / 1686 | 12903 / 12859 / 12895 / 12862 | 79.0 / 78.8 / 79.1 | +0.3 % | +0.1 % | +0.3 % |
    | ventuno-one (x1) | c rand read 4k | 19 / 18 | 492 / 490 / 500 / 486 | 120226 / 119704 / 122066 / 118669 | 53.4 / 53.2 / 54.0 | +0.4 % | -1.5 % | +1.3 % |
    | ventuno-two (x4) | a seq write | 9 / 8 | 1852 / 1852 / 1853 / 1850 | 14131 / 14134 / 14142 / 14111 | 86.3 / 86.4 / 86.7 | -0.0 % | -0.1 % | +0.1 % |
    | ventuno-two (x4) | b seq read | 9 / 8 | 4632 / 4611 / 4628 / 4604 | 35342 / 35177 / 35307 / 35127 | 80.3 / 79.9 / 79.5 | +0.5 % | +0.1 % | +0.6 % |
    | ventuno-two (x4) | c rand read 4k | 19 / 18 | 640 / 637 / 644 / 637 | 156274 / 155414 / 157311 / 155623 | 49.9 / 49.6 / 49.5 | +0.6 % | -0.7 % | +0.4 % |

    (MB/s and IOPS deviations are the same to 0.1 %.) The rand read rate varies per second (ventuno-one 360-655 MB/s per tick), so its iostat row differs most (-1.5 %): iostat's whole-second report boundaries do not line up with ventop's ticks; against the kernel counters over ventop's own ticks the deviation is +0.4 %. Device separation: during every job the NVMe's other direction stayed at <= 0.01 MB/s, and the eMMC at <= 0.32 MB/s, util <= 1.6 % in ventop (iostat the same to 0.01 MB/s). NVMe temperature in ventop: ventuno-one 40.9 -> max 46.9 C, ventuno-two 51.9 -> max 56.9 C; the shown value changed at most every 11 s (10 s cache read on the next 1 s tick). The x1 link costs ventuno-one 64 % of the seq read rate (1691 vs 4632 MB/s), 18 % of the seq write rate (1526 vs 1852 MB/s; the drive's write rate is near the x1 limit) and 23 % of the 4k read IOPS.
