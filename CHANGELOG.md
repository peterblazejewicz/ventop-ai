# Changelog

All notable changes to `ventop-ai` are documented in this file.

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
