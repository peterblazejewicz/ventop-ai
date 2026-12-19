# Changelog

All notable changes to `ventop-ai` are documented in this file.

## [0.7.1] - 2026-12-19

Fixes found by a code review and by new golden tests, plus a code simplification with no change
in behavior: imports instead of full paths, one freshness check for the result caches, and the
three longest TUI and `--oneshot` functions split into one function per section or line, checked
with golden tests of the TUI panels and the `--oneshot` report (111 -> 133 tests). Board check
(ventuno-one, ventuno-two): the simplified build reports the same values as 0.7.0 within
tolerance over 60 s, with the same profile sections and read counts within run-to-run spread.

### Changed

- TUI: each tick no longer builds a per-core frequency list that no panel shows (and, when the
  CPU clusters are unknown, no longer reads every core's `scaling_cur_freq` for it).

### Fixed

- The Action Brain section (`action_brain`, including the CAN byte counters) refreshed on only
  about 35 of 59 ticks of `--stream 1000`, so the counters stepped every 2nd line. Its cache
  lifetime is now 900 ms, like the thermal caches, and it refreshes every tick. Cost on
  ventuno-one, pinned: +0.08 ms CPU per tick on a big core, +0.22 ms on a little core. Log:
  `docs/experiments/2026-12-19-action-brain-900ms.md`.
- Three shared caches (the GLINK interrupt rate tracker, the previous `/proc/stat` sample and
  the user-name cache) used `lock().unwrap()`: after a panic while one of them was held, every
  later use panicked as well, for example every following MCP request. They now recover the
  lock's data, as the other caches already did.
- TUI: the root disk line always said `eMMC Disk`, also when `/` is on an NVMe drive or an SD
  card. It now shows the root drive's kind (`NVMe Disk`, `eMMC Disk`, `SD Card`, or `Disk` when
  the kind is unknown), like the lines of the other drives.
- `--oneshot`: the offload line of a FastRPC process printed `layers=Some(99)`, `threads=Some(4)`,
  `ctx=Some(2048)`, `port=Some(8000)`. It now prints the plain value, or `-` when the setting is
  unknown.
- TUI process table: the magenta highlight of AI processes (names with `llama`, `qnn`, `fastrpc`
  or `arduino`) missed names in other case, such as `Llama-Bench`. It now ignores case, like the
  process filter.
- The little-core cluster label is `Silver` everywhere: the TUI process table Core column and the
  `--oneshot` thread lines said `Silv`, while the cluster headers and temperatures said `Silver`.
  The CPU panel still shortens it to `Silv` below 45 columns.
- `--schema`: the field dictionary had no entry for `stats` (`uptime_secs`, `load_avg_1m`,
  `load_avg_5m`, `load_avg_15m`); it now lists them.

## [0.7.0] - 2026-12-17

Built on edgetop-core 0.3.1 (no core change). Checked on two Ventuno Q boards with a Viper
VP4000M 500GB NVMe at `/data`: NVMe rates, IOPS and util agree with `/proc/diskstats`, `iostat` and
fio within 2 % (1 point for util), before and after a reboot, at PCIe x1 and x4; drive sizes equal
`df -B1`. Cost: the `storage` section adds about 0.08 ms CPU per tick on a big core (pinned,
against 0.6.0). Log: `docs/experiments/2026-12-17-nvme-storage.md`.

### Added

- **NVMe data drive** (the Ventuno Q M.2 slot, `/data`): `storage.drives[]` lists every built-in
  drive (eMMC and NVMe) with its mounted filesystems and usage, read/write rates, IOPS and util;
  NVMe drives add model, firmware, the Composite temperature with the drive's own warning and
  critical limits, and the PCIe link against its maximum. Temperature and link are read every
  10 s on a background thread (`ventop-nvme`), because each temperature read is an admin command
  of 8-12 ms that would otherwise stall a tick. Mounts are re-read every 15 s and filesystems other
  than `/` are sized every 5 s. The flat `storage.*` fields still describe the root drive.
- TUI: one line per extra drive in the Memory & Storage panel (mount, used/total, temperature,
  a red `PCIe x1/4` tag on a narrowed link, rates). `--oneshot` lists every drive and the other
  eMMC mounts (`/boot/efi`, `/var/persist`); MCP `get_ai_diagnostics` headline metrics carry a
  compact `drives` list; `--summary` disk rates are totals over all drives.
- Diagnostics: usage of every mount besides `/` (85 % / 95 %), I/O saturation of extra drives,
  NVMe temperature near or at its limits, and `pcie_link_degraded_<device>`.

### Fixed

- MCP schema: `storage.primary_disk` named a field that does not exist; it now documents
  `storage.primary_device` and `storage.drives[]`.

## [0.6.0] - 2026-12-16

Built on edgetop-core 0.3.1. Measured on two Ventuno Q boards (kernel 6.8.0-1090-qcom) in the
2026-12-15/16 session. Log: `docs/experiments/2026-12-15-board-opt-ledger.md` (rows in brackets).

- **Less CPU than 0.5.1** (both boards, [C2]): `--stream 1000` 13.4 -> 8.3 ms CPU per tick
  (-38 %), `--stream 1000 --proc gnome-shell` 19.3 -> 10.2 ms (-48 %), MCP process CPU for a
  diagnostics + snapshot pair -48 %. Each later build was compared with the one before it
  ([C3], [C4], [C5]) and was not higher beyond noise, except for the temperature fix below.
- **Faster MCP diagnostics** (pinned, median): board power from voltage x current made
  `get_ai_diagnostics` 4.0 ms faster on a big core (19.15 -> 15.14 ms) and 6.2 ms faster on a
  little core (32.45 -> 26.27 ms) ([C4], ventuno-one); with the fan stopped, reading it only every
  15 s took another 0.7 / 1.5 ms off ([C5], ventuno-two). This is wall time, not CPU.
- **Output that changes**: board power is voltage x current, reported to 1 mW (was the power
  register, in 40 mW steps); temperatures are read on every 1 s tick (they were often one tick
  old); a fan that starts while all fans were stopped can show 0 RPM for up to about 15 s. Also:
  MCP calls within 250 ms share one snapshot, snapshot JSON keys are in struct order, idle GPU
  clients are read every 2 s, a `--proc` process that execs into a non-matching program is
  reported as exited. Details below.
- **Cost of fresh temperatures** ([X34t]): about +0.25 ms CPU per tick on a big core and +0.52 ms
  on a little core.
- **File handle cap (edgetop-core 0.3.1)**: at most 768 cached open files, least recently used
  closed first. The boards never reach it (at most 481 open fds), so the eviction path is covered
  by unit tests only ([R1]).
- **Optional board tuning**: README section 8 describes a longer I2C autosuspend delay for the
  INA232 bus (a system setting; ventop-ai does not change it).

### Added
- **Tick profiling with `EDGETOP_PROF` (edgetop-core)**: `EDGETOP_PROF=1` writes the CPU and wall
  time of each part of a tick (GPU, NPU, power and fan, thermals, `--proc`, ...) to stderr as one
  JSON line every `EDGETOP_PROF_EVERY` ticks (default 10); `EDGETOP_PROF=<file>` writes to a file
  (use it with `--mcp`). When the variable is not set it costs nothing measurable. See README,
  "Profiling a Tick".

### Changed
- **New GPU and NPU clients**: ventop-ai no longer walks `/proc` for new processes on every
  rescan. It walks only when a new pid was created since the last walk (the last pid in
  `/proc/loadavg`), and GPU and NPU share one full `/proc` sweep every 15 s (before, each had its
  own, so the sweep often ran twice). A new process that opens the GPU or NPU device within 3 s
  after ventop-ai first sees it is found at the next rescan after the open (at 1 s ticks: NPU within
  2 ticks, GPU within 3). Corner cases wait for the 15 s sweep: a process that opens the device
  later than that, and a pid that was not yet listed in `/proc` during a walk. When GPU or NPU uses the
  sweep that the other one ran, that result is at most about one tick old.
- **Idle GPU clients are read every 2 s**: a GPU client whose engine time and memory did not change
  for 3 reads and for at least 1.9 s is read only every 1.9 s; between reads its last values are
  used. When it becomes busy or allocates memory, GPU busy and VRAM can show this up to 1.9 s + 1
  tick late, and on that first tick busy is spread over the time since the last read, so it can
  show less than the real value for one tick. An idle client that exits can stay in the totals for
  the same time at most.
- **`--proc` thread placement**: while a tracked process uses almost no CPU (its CPU time and
  thread count do not change), `core_distribution` and the big/little thread counts are reused for
  up to 5 s instead of read each tick. CPU % and the big/little % stay exact. With `--threads`
  placement is read each tick, as before.
- **`--proc` and `exec`**: a tracked process that execs into a program that no longer matches is now
  reported as exited (an `exited` event at the next 5 s name re-check). Before, it stayed in the
  tracked list with the values frozen at the exec until it exited. This also applies to a child that
  matched between fork and exec (for example while it still ran as the parent's binary).
- **Snapshot JSON key order**: the MCP snapshot (`get_telemetry_snapshot`, the snapshot resource)
  now writes object keys in struct order (`timestamp_unix`, `timestamp_unix_ms`, `run_facts`, `host`,
  `cpu`, `memory`, ...) instead of alphabetical order. Key sets and values are unchanged; only a
  client that diffs the text or relies on key order sees it.
- **MCP calls within 250 ms share one snapshot (edgetop-core)**: `get_ai_diagnostics` and
  `get_telemetry_snapshot` answer from the previous snapshot when its collect started less than
  250 ms ago, so a diagnostics call followed by a snapshot call pays for one collect. Values can be
  up to 250 ms older, and rate fields in the second call repeat the first call's values. A call 1 s
  later collects again.
- **Board power from bus voltage x current**: on INA2xx power monitors (the Ventuno Q INA232),
  `board_power_watts` is now computed from the bus voltage and current readings (mV x mA) instead
  of read from the power register, which is one I2C read fewer per collect (pinned MCP diagnostics
  about 3.5-4 ms faster on the Ventuno Q). The value is reported to 1 mW, finer than the
  register's 40 mW steps, and is on average about 6 mW higher than the register value. The power
  register is read only when voltage or current is missing; otherwise it is not opened (one open
  file fewer).
- **A stopped fan is read every 15 s**: when the last full fan scan found no spinning fan channel,
  the fan inputs are read only on the 15 s full scan (before: all channels every 3 s, each read a
  slow I2C transfer). This applies on every board. A fan that starts can show 0 RPM for up to about
  15 s plus one collect; a fan that stops is still seen within 3 s. A faulted fan shows 0 RPM as
  before, and its recovery can also show up to about 16 s late. ventop-ai only reads the fan, so
  only the report is late, not the fan.
- **About 10 more open files**: the CAN interface statistics (`operstate`, `rx_bytes`, `tx_bytes`,
  3 files per interface), the GLINK IRQ counter and `/proc/meminfo` now stay open between ticks
  instead of being opened on each read. On the Ventuno Q (3 CAN interfaces) `--stream` has 89-90
  open fds instead of 79. A CAN interface that goes away keeps its 3 fds open until a read fails.
- **Cached file handles are capped (edgetop-core 0.3.1)**: at most 768 files stay open; opening
  one more closes the least recently used, which is opened again on its next read. Failed lookups
  are remembered for 5 s, at most 1024 of them, and the read buffer shrinks back to 64 KiB after a
  read that grew it above 1 MiB. On the Ventuno Q the cap is never reached (at most 481 open fds,
  in the TUI) and nothing changed beyond noise ([R1]); the eviction path is covered by unit tests
  only.

### Performance
- **Less CPU per tick in `--stream`, `--proc` and MCP**: fewer `/proc` walks (see above), `--proc`
  reads its tracked pids from `/proc` directly and lists only new pids, one `/proc/stat` read per
  tick, more cached file handles and zero-copy parsers. Ventuno Q, both boards, against 0.5.1:
  `--stream 1000` 13.4 -> 8.3 ms CPU per tick (-38 %), `--stream 1000 --proc gnome-shell` 19.3 ->
  10.2 ms (-48 %), one-shot `--json` 122 -> 95 ms, MCP process CPU for a diagnostics + snapshot
  pair -48 %. Idle GPU clients (above) save another 0.2-0.8 ms per tick, not in these numbers.

### Fixed
- **Temperatures refresh on every 1 s tick**: the thermals cache (consolidated thermal zones and
  the NSP silicon temperatures) had a 1000 ms lifetime and was stamped at or after its read, so at
  1 s ticks it was still valid on about half the ticks and the temperatures were often one tick
  old. Its lifetime is now 900 ms, so the temperatures are read on every 1 s tick. Cost on the
  Ventuno Q: about +0.25 ms CPU per tick on a big core and +0.52 ms on a little core.

### Documentation
- **README section 8, "Optional Board Tuning: I2C Autosuspend Delay"**: how to keep the INA232's
  I2C controller resumed between collects (`autosuspend_delay_ms` 250 -> 1500), what it gains
  (MCP diagnostics about 3.4 ms faster on a big core, 4.9 ms on a little core, wall time only;
  one board, 2 rounds) and what it costs. ventop-ai never changes this setting.

## [0.5.1] - 2026-12-13

### Fixed
- **`--summary` memory (edgetop-core 0.3.0)**: the summary kept a 288-byte copy of every sample (and the
  tracked process name as a new string) for the marker interval report. It now keeps a small record per
  tick, and only once a marker has arrived. Reports are unchanged (2,000 random runs compared with the
  previous code). 30 min at 500 ms on the Ventuno Q, RSS growth: +64 -> +19 kB/min without markers,
  +66 -> +34 kB/min with a marker every 5 min (0.4.1: +20 kB/min). What remains is the per-metric values
  kept for exact percentiles.
- **`--proc` with `--summary` named a random process when idle**: with several matches at 0 % CPU, the
  report named whichever came last in a hash map (for `--proc gnome-shell`, gnome-shell or the
  calendar server, about half each). Tracked processes are now ordered by CPU, then RSS, then pid.

### Performance
- **`--proc` and the TUI**: sysinfo 0.32 -> 0.37. 0.32 walked all of `/proc` and every thread
  directory even to refresh 2 processes; 0.37 reads only the listed ones, and neither `--proc` nor the
  TUI process table reads sysinfo's threads. Ventuno Q, CPU per tick at 1 s with `--proc gnome-shell`:
  30.3 -> 18.1 ms (with the change below). TUI: 5.8 -> 3.3 % of one core, open fds 885 -> 465.
  Start-up costs 3-6 ms more CPU. The minimum Rust version is now 1.88.
- **`--proc` pid scan**: the 5 s re-check of every pid reads only `comm` (an exec changes it) instead
  of comm, the exe link and cmdline: about 1 ms CPU less per tick.

### Documentation
- **README section 6, "Measured Overhead Across Versions"**: 0.4.0, 0.4.1, 0.5.0 and 0.5.1 measured in
  one session on both boards with the same harness (stream, `--proc`, TUI, one-shot, MCP pinned per core
  type, `--summary` memory). The tests badge said 73; there are 62. The binary is about 1.6 MB, not 1.2 MB.

## [0.5.0] - 2026-12-13

ventop-ai now runs on the shared library [edgetop-core](https://github.com/peterblazejewicz/edgetop-core) 0.2.1
(also used by mutop-ai). To build, clone edgetop-core next to this repository (see `docs/edgetop-core-dependency.md`).
Checked against 0.4.1 on two Ventuno Q boards: same fields and values (248/248 numeric fields), same cost.
Log: `docs/experiments/2026-12-13-edgetop-core-integration.md`.

### Changed
- **Argument parsing, `--json`/`--oneshot`/`--schema`, the NDJSON stream with `--summary` and markers, and the MCP stdio and HTTP/SSE servers come from edgetop-core.** ventop-ai keeps the board probes, the diagnostics, the TUI and its `EdgePlatform` implementation (`src/platform.rs`). The 0.4.1 fixes (procfs read to EOF, SSE on its own threads, compact MCP JSON) moved into the library.
- **Unknown options** report `error: unexpected argument '--x' found` (was `unrecognized option`); exit code 2 as before.
- **`--summary` report layout** comes from edgetop-core: `Big/Little Cores Load` rows, `(C)` units, temperature rows in alphabetical order, `Active Hexagon v75 HTP NPU Share`.
- **`--schema` table** uses edgetop-core's layout (`-` rule, no closing line).
- **MCP tool descriptions** are edgetop-core's text with the board and accelerator names. Tool names, arguments and results are unchanged; `include_raw_thermals` still defaults to false.
- **NPU engine metrics** come from edgetop-core's llama-server slot parser, which also keeps the last decode/prompt rates (`latched_*`).
- **The `ventop://diagnostics/live` resource** leaves out fields that are null.

### Kept from 0.4.1
- `--json`/`--oneshot` measure CPU % over a 250 ms window; Ctrl-C/SIGTERM ends `--stream` and still prints `--summary`; MCP requests keep the `--proc` patterns; the SSE stream ticks every 1000 ms unless `--stream`/`--watch` is given; `get_ai_diagnostics` sends `soc` and `headline_metrics`; raw thermal zones only with `include_raw_thermals=true`.

### Security
- **serde_json 1.0.154 -> 1.0.157** (RUSTSEC-2026-0649, -0650, -0659) and serde 1.0.229 -> 1.0.230 in `Cargo.lock`; `cargo deny check` is clean.

### Fixed (found while checking on the boards)
- **MCP snapshot printed f32 values with every digit** (`63.8` as `63.79999923706055`, about 100 bytes more per snapshot) after the move to the library's payload hook.
- **`--summary` memory grew 5x faster than in 0.4.1** (+111 kB/min at `--stream 500`, 0.4.1: +20 kB/min): edgetop-core 0.2.0 stored a full copy of each sample, strings included. 0.2.1 leaves the strings out (about half, by size); the rest of the difference is a known follow-up. Without `--summary` nothing is stored.

## [0.4.1] - 2026-12-13

Measured on two Ventuno Q boards (kernel 6.8.0-1090-qcom), A/B with the boards swapped or interleaved.
Log: `docs/experiments/2026-12-13-board-overhead-ledger.md`.

### Fixed
- **GLINK IRQ rate was always 0 (`src/file_cache.rs`)**: the fast reader took a short `read()` as EOF, so `/proc/interrupts` (20.5 KB on the board, about 4 KB per read) was cut before the CDSP GLINK line. procfs files are now read to EOF. `glink_interrupts_per_sec` now shows 55-159/s during NPU token generation and 0 when idle.
- **`--json` / `--oneshot` CPU user/system/idle % were averages since boot (`src/snapshot/stream.rs`)**: they are now measured over a 250 ms window.
- **HTTP MCP: one SSE subscriber blocked every other request (`src/mcp.rs`)**: each SSE stream now runs on its own thread with its own `System` (at most 4; a 5th gets `503` with `Retry-After`). A POST during an open stream takes 3.3 ms instead of timing out.

### Changed
- **`--proc` refreshes only processes that can match (`src/sysinfo_ext.rs`)**: name pre-filter from `/proc/<pid>/{comm,exe,cmdline}`, then a subset refresh. `--stream 1000 --proc`: 57 -> 27 ms CPU per tick, open fds 870 -> 80.
- **sysinfo without the `multithread` feature (rayon pool removed)** and per-field process refresh: `--stream 200` 8.8-9.5 % -> 3.8-4.0 % of one core; TUI 9.4-9.7 % -> 5.8-6.1 %.
- **Fewer slow hwmon reads (`src/hardware/power.rs`, `src/hardware/thermals.rs`)**: EMC2305 fan RPM cached for 3 s; thermal zones that take more than 1 ms to read (the 8 PMIC zones) are read at most every 5 s.
- **GPU fdinfo (`src/hardware/gpu.rs`)**: only the fds that point at `/dev/dri` are read each tick.
- **MCP tool results are compact JSON**: `get_ai_diagnostics` 36 -> 17 ms, `get_telemetry_snapshot` 5.5 -> 2.5 ms server time.

## [0.4.0] - 2026-11-02

### Added
- **Full Board Surface Coverage**:
  - **Memory Transfers & Pressure (`src/hardware/memory.rs`)**: Added `/proc/vmstat` page-in/page-out throughput (`KB/s`), major/minor fault rates, Linux PSI (`memory` & `io` `avg10` stall %), and Qualcomm Interconnect (`mem_noc`) bandwidth when available.
  - **Built-in Storage Capacity & I/O (`src/hardware/storage.rs`)**: Added root filesystem capacity (`statvfs`) and live eMMC (`mmcblk0`) delta read/write throughput (`MB/s`), IOPS, and active I/O utilization (`%`).
  - **Ethernet & Wi-Fi Telemetry (`src/hardware/network.rs`)**: Added dynamic discovery and delta RX/TX throughput (`MB/s`, `pkt/s`) for Ethernet (`end0`, link speed/carrier) and WLAN (`wlp3s0`, RSSI `dBm` and link quality `/70` via `/proc/net/wireless`).
  - **Adreno 623 GPU Utilization & VRAM (`src/hardware/gpu.rs`)**: Added GPU busy duty cycle (`%`) from devfreq `trans_stat` and per-process DRM `fdinfo` (`drm-engine-gpu`, `drm-resident-memory` VRAM).
  - **AI Diagnostics Abstraction (`ai_diagnostics`)**: Added high-level `overall_health`, `active_bottlenecks`, `heavy_load_detected`, `load_classification`, and `recommendations` across JSON, stream, and MCP outputs.
- **Headless MCP Server (`src/mcp.rs`)**:
  - Added zero-bloat JSON-RPC 2.0 Model Context Protocol server supporting stdio (`--mcp`) and HTTP/SSE (`--mcp-port <PORT>`, `--mcp-listen <ADDR:PORT>`) with 4 tools (`get_board_facts`, `get_telemetry_snapshot`, `get_ai_diagnostics`, `profile_workload_window`) and 3 resources (`ventuno://telemetry/live`, `ventuno://diagnostics/ai`, `ventuno://hardware/schema`).
- **1:1 Surface Parity**: Unified telemetry surfaces across TUI, `--oneshot`, `--json`/`--stream`, `--summary`, and `--schema`.

### Changed & Fixed
- **Good Citizen Overhead Reduction (6.8x lower CPU in 5 Hz streaming)**:
  - Replaced `System::new_all()` in streaming and TUI loops with selective `RefreshKind`/`ProcessRefreshKind` refreshes, cutting open FDs from `723` to `80` (`-88.9%`) and steady-state `1 Hz` streaming CPU to `0.24%` of the 8-core QCS8275 SoC (`1.95%` of 1 core).
  - Replaced `File::read_to_string` in `FileCache` with a stack-buffered reader (`read_into_string_fast`) and 5-second negative lookup cache (`NEGATIVE_CACHE`), reducing steady-state syscalls at `5 Hz` from `5,630/sec` to `171/sec` (`32.9x` reduction).
  - Cached static sysfs topology (`OnceLock`) across CPU clusters, thermal zones, hwmon devices, GPU devfreq, remoteproc, and network/storage discovery.
- **TUI Process List & Responsive Layout (`src/ui.rs`, `src/sysinfo_ext.rs`)**:
  - Filtered kernel worker threads (`kworker`, `rcu_preempt`, `sugov`, `migration`, etc.) from the TUI Process List and parsed thread counts directly from `/proc/<pid>/stat`.
  - Added responsive layout formatting for sub-100-column terminals and fixed `Swap: None` display when swap is disabled.

## [0.3.9] - 2026-10-23

### Added
- Included EMC2305 fan speed RPM statistics (`min`, `median`, `p90`, `max`) in `--summary` reports.

### Fixed
- Resolved TI INA232 bus (`in1_input`) vs shunt (`in0_input`) voltage channel selection and hardened `hwmon` device priority.
- Cached `hwmon` device names and skipped non-fan thermal nodes during `hwmon` scans.

## [0.3.8] - 2026-10-11

### Added
- Initial release of `ventop-ai` for the Arduino Ventuno Q (Qualcomm Snapdragon QCS8275 AI Brain + STMicroelectronics STM32H5F5 Action Brain).
