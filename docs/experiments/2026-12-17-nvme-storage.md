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

    (MB/s and IOPS deviations are the same to 0.1 %.) The rand read rate varies per second (ventuno-one 360-655 MB/s per tick), so its iostat row differs most (-1.5 %): iostat's whole-second report boundaries do not line up with ventop's ticks; against the kernel counters over ventop's own ticks the deviation is +0.4 %. Device separation: during every job the NVMe's other direction stayed at <= 0.01 MB/s, and the eMMC at <= 0.32 MB/s, util <= 1.6 % in ventop (iostat the same to 0.01 MB/s). NVMe temperature in ventop: ventuno-one 40.9 -> max 46.9 C, ventuno-two 51.9 -> max 56.9 C; the shown value changed at most every 11 s (10 s cache read on the next 1 s tick). The x1 link costs ventuno-one 64 % of the seq read rate (1691 vs 4632 MB/s) and 18 % of the seq write rate (1526 vs 1852 MB/s; the drive's write rate is near the x1 limit). (Corrected in part 2: the 4k random read rate is limited by fio's single unpinned thread, not by the link.)
- Slice 5 (board check, item 5), part 2: clean reboot of both boards (18:16 local, owner go 2026-12-17; `~/AGENTS.md` rule 8 checks passed, board lock taken and removed, `lab-log` entries "Reboot: ..." and "Reboot done: ..."; scripts `tools/reboot_pre.sh`, `tools/reboot_post.sh`), then step 0 and step 1 again, then the cost check on ventuno-two. Raw output: `post-reboot/<board>/{reboot,step0,bench}`, `post-reboot/summary.txt`, `cost/`. At the end `tools/cleanup.sh` removed `/data/cache/fio/` and put `/data/cache/AGENTS.md` back byte for byte (sha256 checked, `lab-log` "fio test folder removed"); nothing of the check is left on `/data`, and no process.
  - Step 0, before vs after the reboot:

    | Board | Before (boot 07:00 / 07:02) | After (boot 18:16) | SMART power_cycles / unsafe_shutdowns before -> after | ventop after | lab-smoke / lab-df after |
    | --- | --- | --- | --- | --- | --- |
    | ventuno-one | 16 GT/s x1 of x4 (LnkSta "downgraded") | 16 GT/s x1 of x4 (LnkSta "downgraded"), boot log `PCIe Gen.4 x1 link up` again | 7 / 5 -> 8 / 5 | `pcie_link` x1 of x4, degraded true, `pcie_link_degraded_nvme0n1`; temp 40.9 C (hwmon 41.85 C) | 0 / 0 |
    | ventuno-two | 16 GT/s x4 of x4 | 16 GT/s x4 of x4 | 9 / 6 -> 10 / 6 | `pcie_link` x4 of x4, degraded false, no diagnosis; temp 50.9 C (hwmon 51.85 C) | 0 / 0 |

    The clean reboot did not change ventuno-one's link width, although the drive counted a power cycle (power_cycles +1, unsafe_shutdowns unchanged on both boards: clean). A reseat (after `sudo poweroff`) is the next step for the owner. ventuno-one's boot again shows the AER burst on PCIe domain 0000 at about 16 s (correctable physical/data-link errors, one uncorrectable non-fatal, "device recovery failed" for ath11k Wi-Fi and xhci); ventuno-two has none. The NVMe's own domain 0001 has no AER line on either board, before or after.
  - Step 1 after the reboot (same method as part 1):

    | Board | Job | ticks / iostat rows | MB/s ventop / kernel / iostat / fio | IOPS ventop / kernel / iostat / fio | util % ventop / kernel / iostat | ventop vs kernel | ventop vs iostat | ventop vs fio |
    | --- | --- | --- | --- | --- | --- | --- | --- | --- |
    | ventuno-one (x1) | a seq write | 9 / 8 | 1516 / 1516 / 1516 / 1513 | 11564 / 11566 / 11567 / 11541 | 89.4 / 89.3 / 89.5 | -0.0 % | -0.0 % | +0.2 % |
    | ventuno-one (x1) | b seq read | 9 / 8 | 1692 / 1673 / 1692 / 1685 | 12905 / 12764 / 12911 / 12856 | 85.4 / 84.5 / 85.1 | +1.1 % | -0.0 % | +0.4 % |
    | ventuno-one (x1) | c rand read 4k | 19 / 18 | 524 / 523 / 518 / 523 | 128013 / 127749 / 126529 / 127731 | 56.2 / 56.2 / 55.8 | +0.2 % | +1.2 % | +0.2 % |
    | ventuno-two (x4) | a seq write | 9 / 8 | 1858 / 1855 / 1860 / 1856 | 14174 / 14149 / 14190 / 14157 | 82.3 / 82.0 / 82.8 | +0.2 % | -0.1 % | +0.1 % |
    | ventuno-two (x4) | b seq read | 9 / 8 | 4637 / 4636 / 4637 / 4609 | 35374 / 35369 / 35376 / 35160 | 82.9 / 82.9 / 82.6 | +0.0 % | -0.0 % | +0.6 % |
    | ventuno-two (x4) | c rand read 4k | 19 / 18 | 470 / 470 / 470 / 469 | 114658 / 114784 / 114735 / 114389 | 53.4 / 53.4 / 53.3 | -0.1 % | -0.1 % | +0.2 % |

    The +1.1 % of ventuno-one seq read against the kernel reference comes from the 0.5 s diskstats interpolation at the window edge: iostat (-0.0 %) and fio (+0.4 %) agree with ventop there. Device separation again clean (NVMe other direction <= 0.01 MB/s, eMMC <= 0.29 MB/s and util <= 1.9 % in ventop, iostat the same). NVMe temperature in ventop: ventuno-one 42.9 -> max 47.9 C, ventuno-two 51.9 -> max 56.9 C, value changes at least 11 s apart. Sequential rates are the same as before the reboot to 1 % (link unchanged). The 4k random read rate moved between runs (ventuno-two 640 -> 470 MB/s, ventuno-one 492 -> 524 MB/s) because fio's single unpinned thread was CPU-bound (78-88 % usr+sys in every 4k job), so it is not a link comparison; ventop followed fio in each run.
  - Cost check (ventuno-two, x4, 18:20-18:29, `tools/cost_round.sh`, summaries `cost/C_summary_s6_nvme.txt` from `tools/costsum.py` (copy of S6A `s6asum.py`) and `cost/C_sections_s6_nvme.txt` from `tools/costsections.py`): pinned 60 s `--stream 1000`, `EDGETOP_PROF=1 EDGETOP_PROF_EVERY=1`, base s6 vs candidate, round 1 base first, round 2 candidate first; fan 2760-2830 rpm, load <= 0.74 at the starts, `clean` after each round. us CPU per tick, 59 measured ticks per run.

    | Core | Round | Process CPU mean delta (cand - base) | median delta | `storage` section delta | `storage.statvfs` n base -> cand, us/occ, amort delta | `storage.mounts` n, us/occ, amort | `storage.nvme_slow` n, us/occ, amort |
    | --- | --- | --- | --- | --- | --- | --- | --- |
    | cpu2 | r1 | +323 | +585 | +159 | 22 -> 92, 24, +26 | 10, 263, +45 | 5, 412, +35 |
    | cpu2 | r2 | +290 | +531 | +172 | 22 -> 96, 24, +29 | 10, 287, +49 | 5, 455, +39 |
    | cpu2 | all | +307 | +480 | +165 | 44 -> 188, 24, +28 | 20, 275, +47 | 10, 434, +37 |
    | cpu5 | r1 | +764 | +1124 | +502 | 21 -> 84, 77, +86 | 10, 757, +128 | 5, 1229, +104 |
    | cpu5 | r2 | +530 | +1687 | +525 | 22 -> 88, 81, +93 | 10, 745, +126 | 5, 1271, +108 |
    | cpu5 | all | +647 | +336 | +513 | 43 -> 172, 79, +90 | 20, 751, +127 | 10, 1250, +106 |

    Where the process delta goes (all rounds, cpu2): `storage` +165, `emit` +11 (larger JSON), `sysinfo` +18, `thermals` +24; `gpu` +192 and `npu` -81 are the usual run-to-run swings of those sections (S6A saw +-400 us), not this change. Inside `storage` on cpu2: statvfs of 4 mounts instead of 1 (+28), `/proc/mounts` parse every 5 s (275 us CPU per read, +47), NVMe hwmon temperature every 10 s (434 us CPU per read, +37; occurrences every 11-12 ticks), and the per-tick rest (second `stat` read, drive list, diagnostics) about +53. Wall per occurrence: `storage.nvme_slow` median 9.0 ms (max 11.7 ms) on cpu2, 10.6 ms on cpu5, so one tick in about 11 is delayed by about 9 ms (thermals age at emit p90 9 ms vs 2 ms in base on cpu2); `storage.mounts` 0.27 ms, `statvfs` 24 us.
  - Verdict. Readings: ventop-ai's `storage.drives[nvme0n1]` read/write MB/s, IOPS and util match the kernel counters, iostat and fio within the tolerance of 2 % on rates and IOPS (and 1 percentage point on util) over full-load windows, on both boards, before and after the reboot (largest deviation 1.5 %, from iostat's whole-second boundaries on the bursty 4k job). PCIe link and the `pcie_link_degraded_nvme0n1` diagnosis match sysfs and lspci on both boards; temperature matches hwmon and refreshes on the 10 s cache. The eMMC entry stays idle during NVMe load (device separation correct). Cost: the `storage` section costs +165 us per tick on cpu2 (budget about +150 us), so it is about 10 % over the budget; with the larger emit it is about +176 us. The largest parts are the `/proc/mounts` parse (+47) and the NVMe temperature read (+37 CPU, 9 ms wall every 11 ticks). No code changed (worker brief): the owner decides whether this is acceptable or whether the mounts refresh (for example 10 s, or only when `/proc/mounts` polls readable) and the temperature read off the tick thread are worth a follow-up.
- Slice 6 (cost trims after the board check: +165 us on cpu2 against about +150): mounts every 15 s (was 5 s), statvfs of mounts other than `/` every 5 s (was 2 s), NVMe temperature and link on a `ventop-nvme` thread every 10 s (the 8-12 ms read no longer stalls a tick; first tick reads in place so `--oneshot` has a value). Tests 98 + 7 + 6 pass. ventuno-two: `--oneshot` Temp 50.9 C and x4 of x4; thread `ventop-nvme` present; its read syscalls 0 -> 10 -> 20 at 10 s steps. Binary `ventop-ai-nvme6` sha256 `dca4a580852968ddfcbaef6e6e1c67c8f2994654540cc985c1257d91d1c40c43`.
- Slice 6 cost check (ventuno-two, x4, 18:35-18:44 local, same method as the Slice 5 cost check): base `ventop-ai-s6` `cf05cc70…970f` vs candidate `ventop-ai-nvme6` `dca4a580…0c43` (both sha256 checked on the board), pinned 60 s `--stream 1000`, `EDGETOP_PROF=1 EDGETOP_PROF_EVERY=1`, round 1 base first, round 2 candidate first; no other ventop/llama/fio process at the start, load <= 0.06, fan 2754-2828 rpm, `clean` after each round. Raw output, the round script `cost6_round.sh` (copy of `tools/cost_round.sh` with the new binary and output folder) and the summaries `C_summary_s6_nvme6.txt` (`costsum6.py`: `tools/costsum.py` plus `storage.nvme_first`, tick wall and storage wall) and `C_sections_s6_nvme6.txt` (`costsections6.py`): `runs-2026-12-17/NVMe/cost6/`. us CPU per tick, 59 measured ticks per run (first window skipped).

  | Core | Round | Process CPU mean delta (cand - base) | median delta | `storage` section delta | `storage.statvfs` n base -> cand, us/occ, amort delta | `storage.mounts` n, us/occ, amort | `storage.nvme_slow` / `nvme_first` in measured ticks | CPU outside the tick delta (`ventop-nvme` thread) |
  | --- | --- | --- | --- | --- | --- | --- | --- | --- |
  | cpu2 | r1 | +324 | +155 | +82 | 21 -> 49, 29, +15 | 3, 245, +12 | 0 / 0 | +49 |
  | cpu2 | r2 | +228 | +99 | +84 | 22 -> 51, 28, +13 | 3, 313, +16 | 0 / 0 | +42 |
  | cpu2 | all | +276 | +178 | +83 (was +165) | 43 -> 100, 28, +14 (was +28) | 6, 279, +14 (was +47) | 0 / 0 (was 10 nvme_slow, +37) | +45 |
  | cpu5 | r1 | +1211 | +2111 | +304 | 20 -> 52, 86, +56 | 3, 890, +45 | 0 / 0 | +176 |
  | cpu5 | r2 | +540 | -1239 | +293 | 20 -> 51, 98, +62 | 3, 710, +36 | 0 / 0 | +149 |
  | cpu5 | all | +876 | +520 | +298 (was +513) | 40 -> 103, 92, +59 (was +90) | 6, 800, +41 (was +127) | 0 / 0 (was 10, +106) | +163 |

  `storage.nvme_slow` no longer exists; `storage.nvme_first` occurs once per run, in window 0 only (the in-place first read, 6.4-7.1 ms wall, 236-799 us CPU), never in a measured tick. `storage.mounts` now runs every 15 s (3 per 59 ticks), statvfs of the 3 other mounts every 5 s. The NVMe read moved to the `ventop-nvme` thread: process CPU minus tick CPU rises by +45 us per tick on cpu2 (+163 on cpu5), which matches the earlier 434 us per read every 10 s; it is in the process total but not in the `storage` section. The per-tick rest inside `storage` (second `stat` read, drive list, diagnostics) is about +55 on cpu2, unchanged. Other cpu2 deltas: `thermals` +35, `emit` +9, `npu` +119 (r1 +232, r2 +6) and on cpu5 `gpu` +1253 / `npu` -1021 are the usual run-to-run swings of those sections, not this change. Tick timing (cpu2, all rounds): `storage` wall per tick max 0.45 ms, p90 0.16 ms, 0 ticks >= 5 ms (Slice 5 candidate: max 11.80 ms, p90 0.48 ms, 10 ticks >= 5 ms); thermals age at emit p90 1 ms, max 14 ms, the same as the base (Slice 5 candidate: p90 9 ms); tick wall p90 33.9 ms vs base 35.3 ms. cpu5: `storage` wall max 1.58 ms (was 13.06 ms), thermals age p90 4 ms, the same as the base (was 12 ms). Verdict: within the budget. The `storage` section costs +83 us per tick on cpu2 (budget about +150 us; Slice 5 +165 us); with the `ventop-nvme` thread it is about +128 us, and about +137 us with the larger emit. The 9 ms tick delay every 11th tick is gone.
- Re-test after the owner reseated ventuno-one's NVMe (boot 20:07, `PCIe Gen.4 x4 link up`, lspci x4, power_cycles 10, unsafe_shutdowns 5): one 2 GiB file written once (`--io_size=2G`, fio io_bytes 2147483648, SMART Data Units Written +2.15 GB), then the earlier read jobs, file and folder removed, `/data/cache/AGENTS.md` restored (sha256 OK). fio: seq write 1M qd16 1802 MB/s (1.2 s, one pass), seq read 1M qd16 10 s **4600 MB/s** (x1: 1686-1691), rand read 4k qd32 20 s 519 MB/s / 126.7k IOPS (CPU-bound, 79 %). Same as ventuno-two at x4 (seq read 4604-4637). Raw: `runs-2026-12-17/NVMe/retest-reseat/`.
