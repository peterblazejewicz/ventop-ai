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
