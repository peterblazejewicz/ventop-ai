# ⚡ ventop-ai

### System and NPU Monitor for Arduino Ventuno Q
*Qualcomm Snapdragon QCS8275 (Hexagon v75 40 TOPS HTP) + STMicroelectronics STM32H5F5 Cortex-M33*

[![Platform](https://img.shields.io/badge/Platform-Arduino%20Ventuno%20Q-00878F?logo=arduino)](https://www.arduino.cc/)
[![Target](https://img.shields.io/badge/Target-aarch64--unknown--linux--gnu-blue)]()
[![Overhead](https://img.shields.io/badge/CPU%20Overhead-%3C0.5%25%20of%208%20cores-brightgreen)](#6-measured-overhead-across-versions)
[![License](https://img.shields.io/badge/License-MIT%20AND%20BSD--3--Clause-blue.svg)](LICENSE)
[![Tests](https://img.shields.io/badge/Tests-133%20passed-brightgreen)]()
[![Rust](https://img.shields.io/badge/Rust-1.88%2B%20%282021%20Edition%29-orange)]()

Low-overhead system monitor and Hexagon NPU telemetry daemon for the **Arduino Ventuno Q** single-board computer (Qualcomm Snapdragon QCS8275 SoC + STM32H5F5 MCU).

It has a terminal dashboard (TUI) for operators, and JSON/NDJSON streams with phase markers, thread placement and statistical summaries for benchmark pipelines and AI agents that tune on-device inference.

![ventop-ai Live Dashboard on Arduino Ventuno Q](docs/assets/ventop-ai-live-demo.gif)

---

## 1. Quick Start & CLI Reference

`ventop-ai` needs no configuration and detects the available hardware:

> [!TIP]
> **Privileged vs. unprivileged**:
> Unprivileged, `ventop-ai` monitors CPU, GPU devfreq, power, fans, thermals, CAN and serial.
> For exact kernel **DMA-BUF VRAM accounting** (`/sys/kernel/debug/...`) and processes owned by other users, run with `sudo` (e.g. `sudo ventop-ai`), or see [Section 8](#8-permissions--on-target-setup) for a non-root setup.

```bash
# Launch interactive terminal UI (TUI) dashboard (add `sudo` for full kernel DMA-BUF VRAM)
ventop-ai
# or: sudo ventop-ai

# Output a single human-readable snapshot and exit
ventop-ai --oneshot

# Output a single structured JSON telemetry snapshot to stdout and exit
ventop-ai --json | jq .hexagon_npu

# Stream continuous NDJSON snapshots every 200ms
ventop-ai --stream 200

# Calibrate idle power baseline from live sensor at startup
ventop-ai --calibrate-idle

# Track specific processes with thread placement on Big vs Little cores
ventop-ai --stream 500 --proc llama-server,arduino-router

# Profile a timed inference run with phase markers and statistical summary
ventop-ai --stream 200 --duration 60 --mark-file /tmp/event.mark --summary

# Start headless Model Context Protocol (MCP) server over stdio or HTTP/SSE
ventop-ai --mcp
ventop-ai --mcp-port 8765

# Discover comprehensive machine-readable JSON schema and field dictionary
ventop-ai --schema
```

### CLI Options

| Flag | Argument | Description |
|---|---|---|
| `-j`, `--json` | *None* | Output a single JSON snapshot to `stdout` and exit |
| `-1`, `--oneshot` | *None* | Output a single plaintext telemetry snapshot to `stdout` and exit |
| `-s`, `--stream` | `[MS]` | Stream continuous NDJSON snapshots at interval in milliseconds (default: `200ms`) |
| `-w`, `--watch` | `[SECS]` | Stream continuous NDJSON snapshots at interval in seconds (default: `1s`) |
| `-d`, `--duration` | `<SECS>` | Run streaming session for specified duration in seconds and exit |
| `--summary` | *None* | Output statistical summary report (min/median/p90/max) upon stream exit |
| `--mark-file` | `<PATH>` | Inject dynamic phase event markers from file into top-level `.marker` field |
| `-p`, `--proc` | `<NAMES>` | Track specific processes and thread-to-core placement (comma-separated) |
| `-t`, `--threads` | *None* | Include thread-level placement decomposition in JSON snapshots |
| `--active-threshold-pct`| `<PCT>` | CPU threshold % for tracked process co-activity (default: `50.0`) |
| `--calibrate-idle` | *None* | Calibrate board idle power baseline at startup from live sensor |
| `--idle-baseline-w` | `<W>` | Override board idle power baseline in Watts (default: `11.3 W`) |
| `--mcp` | *None* | Run headless Model Context Protocol (MCP) JSON-RPC 2.0 server over `stdio` |
| `--mcp-port` | `<PORT>` | Run headless MCP HTTP + SSE server on `<PORT>` (`GET /sse`, `POST /mcp`) |
| `--mcp-listen` | `<ADDR:PORT>` | Bind headless MCP HTTP + SSE server to specific `<ADDR:PORT>` |
| `--schema` | *None* | Print comprehensive JSON schema and field dictionary and exit |
| `-v`, `--version` | *None* | Print version information and exit |
| `-h`, `--help` | *None* | Print command-line help message and exit |

---

## 2. Architecture: The Dual-Brain Edge Platform

The board pairs a Qualcomm SoC for AI inference with an STMicro MCU for hard real-time control:

```
+-----------------------------------------------------------------------------------+
|                            ARDUINO VENTUNO Q                                      |
|                                                                                   |
|  +-------------------------------------+   +-----------------------------------+  |
|  |     "THE AI BRAIN" (Qualcomm)       |   |    "THE ACTION BRAIN" (STMicro)   |  |
|  |   Snapdragon QCS8275 (Monaco-Monza) |   |    STM32H5F5 Cortex-M33 @ 250MHz  |  |
|  |   - 8 Cores: 4x A78C + 4x A55       |   |    - Hard real-time control       |  |
|  |   - Adreno 623 GPU (479 - 877 MHz)  |   |    - Deterministic GPIO, PWM, I2C |  |
|  |   - Hexagon v75 HTP NPU (40 TOPS)   |   |    - 3x CAN-FD buses (can0..can2) |  |
|  |   - 16 GB LPDDR5 | 64 GB eMMC       |   |    - Arduino Core on Zephyr RTOS  |  |
|  |   - Linux 6.8 / Ubuntu 24.04 LTS    |   +-----------------+-----------------+  |
|  +------------------+------------------+                     │                    |
|                     │                                        │                    |
|                     └─────────► Internal USB 2.0 CDC-ACM ◄───┘                    |
|                                 (/dev/ttySTM0, 115200 baud)                       |
|                                 arduino-router (MsgPack RPC)                      |
+-----------------------------------------------------------------------------------+
```

---

## 3. Telemetry Subsystems & Hardware Discovery

`ventop-ai` discovers devices from sysfs/procfs at run time; no device indices or file offsets are hardcoded.

### A. Qualcomm Snapdragon QCS8275 ("AI Brain")
- **CPU (8 Cores)**:
  - Cluster topology from `/sys/devices/system/cpu/cpufreq/policy*`:
    - **Gold Cluster (Cores 0–1)**: Cortex-A78C (typical max ~2.11 GHz)
    - **Prime Cluster (Cores 2–3)**: Cortex-A78C (typical max ~2.36 GHz)
    - **Silver Cluster (Cores 4–7)**: Cortex-A55 (typical max ~1.96 GHz)
  - Reports cluster utilization and the Big vs Little core split. If cpufreq nodes are unreadable, reports `unavailable`; it does not substitute static frequencies.
- **Qualcomm Hexagon Tensor NPU (40 dense TOPS)**:
  - **Remoteproc state**: CDSP remoteproc status (`running` / `offline`).
  - **FastRPC clients**: scans `/proc/*/fd` for handles to `/dev/fastrpc-cdsp*`; background system daemons (`cdsprpcd`, `adsprpcd`, audio routers) are excluded.
  - **Inference activity**: `Active (Token Generation)`, `Active (Prompt Processing)`, `Active (FastRPC RPC)`, `Idle (Model Loaded)` or `Idle`. An active state requires an active client process or a verified inference power delta; high idle power without a client reports `Idle`.
  - **Token speed (TPS)**: prompt and generation speeds from `/slots`, with task-latching retention.
  - **Terminal token count**: latched even when slots go idle between polling ticks.
  - **DMA-BUF VRAM**: megabytes allocated to CDSP SMMU context banks (`compute-cb@1`..`@12` via `/sys/kernel/debug/dma_buf/bufinfo`); `null` when debugfs is unmounted or the process is unprivileged.
  - **GLINK mailbox rate**: transaction rate of the CDSP mailbox IRQ in `/proc/interrupts`; CDSP lines are told apart from audio ADSP lines.
  - **Thermals**: from `/sys/class/thermal/thermal_zone*` by sensor type (`nsp-*`: Core vector, HMX matrix, VTCM).
  - **Thermal throttling**: from cooling devices matching `cdsp`, `cdsp_sw`, or `nsp_cooling`.
- **Qualcomm Adreno 623 GPU**:
  - Found under `/sys/class/devfreq/*gpu*` or `*kgsl*`. Reports clock frequency and governor, or `Off`/`Unavailable` when powered down.

### B. STMicroelectronics STM32H5F5 ("Action Brain")
- Internal USB CDC-ACM serial link (`/dev/ttySTM0` or `/dev/ttyACM*`), verified by USB vendor ID (`0483` STMicro, `2341` Arduino).
- Unix socket connection status to `arduino-router.service` on `/var/run/arduino-router.sock`.
- Link state and I/O byte counters for 3x CAN-FD buses (`can0`, `can1`, `can2`).

### C. Power & Thermals
- **TI INA232 power monitor**: found via `/sys/class/hwmon/*/name`; voltage, current and board power in Watts.
- **Power above idle**: `power_above_idle_w`, computed against the calibrated baseline.
- **Microchip EMC2305 fan controller**: found via `/sys/class/hwmon/*/name`; PWM tachometer RPM.
- **Thermals**: 48 TSENS channels condensed into 6 zones (`CPU Gold`, `CPU Silver`, `GPU`, `Hexagon NPU`, `LPDDR5 RAM`, `Board / PMIC`).
- **Network**: Ethernet and WLAN interfaces with link state and speed (sysfs), RX/TX rates (`/proc/net/dev`), and WLAN signal and link quality (`/proc/net/wireless`).
- **Memory transfers & pressure**: page-in/out and page-fault rates from `/proc/vmstat`, and PSI stall averages from `/proc/pressure/{cpu,memory,io}`.

### D. Storage (eMMC and M.2 NVMe)
- **Every built-in drive** from `/sys/block` (eMMC `mmcblk*`, NVMe `nvme*n*`, `sd*`, `vd*`; removable media skipped) in `storage.drives[]`: kind, model, capacity, each mounted filesystem with used / available bytes (`statvfs`), read and write MB/s, IOPS and util from `/sys/block/<dev>/stat`. The flat `storage.*` fields still describe the drive that holds `/`.
- **NVMe extras**: firmware, the Composite temperature from the drive's hwmon with its own warning and critical limits, and the PCIe link (`current_link_speed` / `width` against the maximum). A narrowed link, for example x1 of x4, is reported as `pcie_link_degraded_<device>`. Temperature and link are read every 10 s on a background thread, because each temperature read is an admin command that takes 8-12 ms.
- **TUI and text**: one extra line per drive in the Memory & Storage panel (`NVMe Disk : /data ... 42C | R: W:`, a red `PCIe x1/4` tag on a narrowed link); `--oneshot` lists every drive and mount.
- **Diagnostics**: mounts besides `/` at 85 % / 95 % full, I/O saturation of extra drives, NVMe temperature near or at its limits, narrowed PCIe link.

---

## 4. Interactive Terminal UI (TUI)

Run `ventop-ai` without arguments in a terminal with 256 colors:

```bash
ventop-ai
```

![ventop-ai Terminal Dashboard Breakdown](docs/assets/ventop-ai-dashboard.png)

*ventop-ai 0.7.0 on `ventuno-one` (idle, 2026-12-17): the eMMC and the M.2 NVMe at `/data` side by side in the storage panel.*

### Panels

- **Header**: board and SoC names, uptime, and the load average over 1, 5 and 15 minutes.
- **CPU Subsystem (8 Cores)**: total CPU, then per cluster (Gold, Prime, Silver) the load, the current clock and the clock range with the governor, then the load of every core.
- **Dual-Brain Telemetry (AI + Action)**:
  - *The AI brain*: the Hexagon NPU state (`running` with `[Idle]` or the active workload), core geometry, NPU temperatures and throttling, running LLM workloads or `Idle`, whether `/dev/fastrpc-cdsp` is ready, how the NPU memory is allocated, and the Adreno 623 GPU clock, busy %, GPU memory and governor.
  - *The action brain*: the STM32H5 serial link, the `arduino-router` socket and the three CAN buses.
- **Memory, Transfers & Built-in Storage**:
  - LPDDR5 RAM used and available, swap (and ZRAM when present).
  - `Mem Xfer`: page-in and page-out rate (`/proc/vmstat`), page faults per second, and memory and I/O pressure (PSI `some avg10` from `/proc/pressure`).
  - `eMMC Disk`: the drive that holds `/`, its usage, read and write rates and util. The label
    follows the drive's kind (`NVMe Disk` or `SD Card` when `/` is on one of those; since 0.7.1).
  - `NVMe Disk` (since 0.7.0): one line per extra built-in drive, here the M.2 NVMe at `/data`, with usage, drive temperature, rates and util; a red `PCIe x1/4` tag appears when the link runs narrower than the drive supports.
- **Power, Thermals & Network (ETH / Wi-Fi)**: board power with bus voltage and current from the INA232, fan RPM, temperatures (CPU Gold and Silver, GPU, NPU, RAM, PMIC), Ethernet link state, speed and RX/TX rates (`/proc/net/dev`), and WLAN signal in dBm and link quality (`/proc/net/wireless`) with RX/TX rates.
- **Process List**: PID, name, user, CPU %, memory %, nice, the core it last ran on with its cluster, thread count and state.
- **Footer**: keys and the big/little core map (big 0-3 Cortex-A78C, little 4-7 Cortex-A55).

### Keyboard Controls

| Key | Action |
|:---|:---|
| `q`, `Q`, `Esc` | Exit monitor |
| `▲`, `▼` or `j`, `k` | Scroll process table up / down |
| `PageUp`, `PageDown` | Scroll process table by 10 rows |
| `Home`, `g` | Jump to top of process table |
| `c` | Sort process table by CPU % |
| `m` | Sort process table by Memory % |
| `p` | Sort process table by PID |
| `n` | Sort process table by Name |
| `/` | Filter process table by name (case-insensitive substring) |

---

## 5. Automated Benchmarking & Telemetry Streaming (NDJSON)

Structured telemetry for benchmark harnesses, CI test runners and AI agents.

### Interval CPU Percentages
In streams, the CPU percentages (`user_pct`, `system_pct`, `iowait_pct`, `idle_pct`) are computed from the tick deltas since the previous sample:

$$\Delta_{\text{total}} = \Delta_{\text{user+nice}} + \Delta_{\text{system+irq+softirq}} + \Delta_{\text{iowait}} + \Delta_{\text{idle}}$$

Hardware interrupt (`irq`) and softirq time count in `system_pct`, so the categories sum to 100.0% ($\pm 0.1\%$ under single-decimal rounding).

### Unavailable Data
When a sensor or interface is unmonitored, powered off or unreadable:
- NDJSON snapshots emit `null` fields (e.g. `"governor": null`, `"vram_allocated_mb": null`).
- The TUI shows `Off` or `Unavailable`; it shows no placeholder values.

### Phase Markers (`--mark-file`)
A test harness or agent can write phase strings to a marker file during a benchmark (e.g. `START_PREFILL`, `START_DECODE`, `BENCHMARK_END`):

```bash
# In benchmark script:
echo "BENCHMARK_PROMPT_512" > /tmp/ventop.marker

# ventop-ai injects the marker into the top-level NDJSON stream:
# {"timestamp_unix_ms": 1728634800120, "marker": "BENCHMARK_PROMPT_512", ...}
```
With `--summary`, the statistics at the end of the session are split by marker interval.

### Thread Placement on Big vs Little Cores (`--proc`)
On asymmetric CPUs, LLM worker threads on Silver (A55) cores lower token throughput. `--proc` shows the core each worker thread runs on:

```json
{
  "pid": 170345,
  "name": "llama-server",
  "cpu_pct": 398.2,
  "big_cores_cpu_pct": 398.2,
  "little_cores_cpu_pct": 0.0,
  "rss_mb": 2460,
  "thread_count": 4,
  "big_cores_count": 4,
  "little_cores_count": 0,
  "threads": [
    { "tid": 170350, "name": "llama-worker-0", "cpu_core": 0 },
    { "tid": 170351, "name": "llama-worker-1", "cpu_core": 1 },
    { "tid": 170352, "name": "llama-worker-2", "cpu_core": 2 },
    { "tid": 170353, "name": "llama-worker-3", "cpu_core": 3 }
  ]
}
```

### JSON Schema (`--schema`)
Pipelines and AI agents can run `ventop-ai --schema` to read the field dictionary and types before they parse a stream. The schema covers all emitted fields, including `cpu.user_pct`, `hexagon_npu.vram_allocated_mb`, `hexagon_npu.throttle_level`, `power_fan.board_voltage_v`, and `power_fan.board_current_a`.

---

## 6. Measured Overhead Across Versions

CPU time that ventop-ai itself uses on an Arduino Ventuno Q (QCS8275, 4 big Cortex-A78C + 4 little
Cortex-A55 cores, kernel 6.8.0-1090-qcom, idle GNOME desktop), measured with
[`docs/experiments/tools/bench.py --quick`](docs/experiments/tools/bench.py) on both boards, one ventop-ai
process at a time, the boards in opposite version order. Values are `ventuno-one / ventuno-two`.
0.4.0-0.5.1 were measured on 2026-12-13 (16:48-16:56 CEST; 0.5.1 built from `8a38053`, the same code as
the `v0.5.1` tag). 0.6.0 and 0.7.0 were measured on 2026-12-17 (21:05-21:11 CEST) from the release
packages, together with 0.5.1 again: 0.5.1 matched its 2026-12-13 values within noise, so the columns
compare. Unpinned runs vary by 1-2 ms per tick with the core the scheduler picks.

| Mode | 0.4.0 | 0.4.1 | 0.5.0 | 0.5.1 | 0.6.0 | 0.7.0 |
|---|---:|---:|---:|---:|---:|---:|
| `--stream 1000`: CPU ms per tick | 41.2 / 34.9 | 12.6 / 12.8 | 12.3 / 12.2 | 12.7 / 13.1 | 7.4 / 6.5 | 6.7 / 8.7 |
| `--stream 200`: % of one core | 6.4 / 9.5 | 2.6 / 2.5 | 2.5 / 2.6 | 2.6 / 2.6 | 1.1 / 1.3 | 1.4 / 1.4 |
| `--stream 1000 --proc gnome-shell`: CPU ms per tick | 144 / 140 | 29.5 / 30.8 | 30.2 / 29.9 | 18.0 / 18.0 | 8.6 / 9.2 | 8.8 / 9.7 |
| `--stream 1000 --proc gnome-shell`: open fds | 881 | 80-81 | 80-81 | 80-81 | 89 | 91 |
| TUI (160x48): % of one core | 10.0 / 10.2 | 5.5 / 5.4 | 5.3 / 5.5 | 3.2 / 3.2 | 2.7 / 2.6 | 2.8 / 2.8 |
| TUI: open fds | 894-898 | 887 | 885-893 | 461-462 | 474-485 | 475-488 |
| `--json` one-shot: CPU ms, median of 10 | 112 / 113 | 131 / 115 | 113 / 148 | 114 / 115 | 74 / 112 | 89 / 99 |
| MCP `get_telemetry_snapshot`: text bytes | 7,554 | 5,343-5,348 | 5,327-5,340 | 5,371-5,379 | 5,333-5,352 | 6,531-6,542 |

- **Share of the board**: at 0.7.0, `--stream 1000` uses 0.67-0.87 % of one core, which is 0.08-0.11 % of
  the 8 cores; `--stream 200` 0.18 %, `--proc` at 1 s 0.11-0.12 %, the TUI 0.35 % (0.5.1: 0.16 %, 0.32 %,
  0.23 %, 0.40 %).
- **0.7.0 against 0.6.0**: the same CPU within noise; output is larger because of the drive list
  (snapshot text +1.2 kB, each stream line +1.2 kB, diagnostics text 822 -> 1,101 bytes).
- **`--json` one-shot** takes 350-420 ms wall time in every version: it measures CPU load over a 250 ms
  window (since 0.4.1; 0.4.0 reported averages since boot).
- **MCP latency depends on the core** the scheduler picks, so it is measured pinned (`taskset` on the
  harness and the server it starts, 10 calls per tool). The time is the round trip from writing the
  request to reading the response:

| MCP round trip (median) | 0.4.0 | 0.4.1 | 0.5.0 | 0.5.1 | 0.6.0 | 0.7.0 |
|---|---:|---:|---:|---:|---:|---:|
| `get_ai_diagnostics`, big core 0 | 34.3 ms | 15.8-16.2 ms | 14.1-15.0 ms | 13.0-14.1 ms | 7.3-7.6 ms | 7.9-8.6 ms |
| `get_ai_diagnostics`, little core 5 | 82-84 ms | 46-48 ms | 42.9-48.7 ms | 47.1-49.2 ms | 22.4-25.3 ms | 27.3-28.7 ms |
| `get_telemetry_snapshot`, big core 0 | 4.0-4.1 ms | 2.4-2.6 ms | 2.7 ms | 2.7-2.8 ms | 0.25 ms | 0.28-0.30 ms |

  All on ventuno-one, 2 rounds each: 0.4.0 and 0.4.1 in the 2026-12-13 night session, 0.5.0 and 0.5.1 in
  the afternoon session, 0.6.0 and 0.7.0 on 2026-12-17. On that day the little core was about 15 %
  faster for every version (0.5.1: 38.7-43.4 ms), so compare 0.6.0 and 0.7.0 on core 5 with that.
  On core 0, 0.5.1 matched (13.7-14.9 ms, snapshot 2.6 ms).

- **`--summary` memory** (RSS growth at `--stream 500`, no markers, 30 min): 0.4.1 +20 kB/min, 0.5.0
  +64 kB/min, 0.5.1 +19 kB/min. The summary keeps every value for exact percentiles, so it grows by
  about 160 bytes per tick for as long as it runs. Without `--summary` nothing is kept.
- **Older numbers**: the 0.4.0 CHANGELOG gave 1.95 % of one core for 1 Hz streaming; with this harness
  0.4.0 measures 3.5-4.1 % (`--stream 1000`, 35-41 ms per tick).
- **Optimisation logs**: how 0.6.0 got its gains is in `docs/experiments/2026-12-15-board-opt-ledger.md`
  (other test settings: 200 ms ticks, MCP pinned to cores 2 and 5). The cost of the 0.7.0 drive list,
  measured pinned per code section (+0.08 ms per tick on a big core), is in
  `docs/experiments/2026-12-17-nvme-storage.md`.

What changed, version by version: [CHANGELOG.md](CHANGELOG.md). Step-by-step logs:
`docs/experiments/2026-12-13-board-overhead-ledger.md` (0.4.0 -> 0.4.1),
`docs/experiments/2026-12-13-edgetop-core-integration.md` (0.5.0),
`docs/experiments/2026-12-13-soak-and-proc.md` (0.5.1 and the 0.4.0-0.5.1 columns),
`docs/experiments/2026-12-17-readme-overhead.md` (the 0.6.0 and 0.7.0 columns, raw data in
`docs/experiments/runs-2026-12-17/V/`).

---

## 7. Build, Testing & Cross-Compilation Runbook

`ventop-ai` builds with the standard Rust toolchain (Rust 1.88+). It depends on the shared [edgetop-core](https://github.com/peterblazejewicz/edgetop-core) library by path, so clone it next to this repository first:

```bash
git clone https://github.com/peterblazejewicz/edgetop-core.git ../edgetop-core
```

### Cross-Compiling for `aarch64-unknown-linux-gnu`
From Linux or Windows WSL2 (Ubuntu 24.04 LTS Noble):

```bash
# 1. Install prerequisites
sudo apt-get update
sudo apt-get install -y gcc-aarch64-linux-gnu libc6-dev-arm64-cross
rustup target add aarch64-unknown-linux-gnu

# 2. Run unit, CLI, and synthetic fixture tests (edgetop-core must be cloned next to this repo)
cargo test

# 3. Verify static analysis (zero warnings, zero dead-code allows)
cargo clippy --all-targets -- -D warnings

# 4. Build optimized release binary
cargo build --target aarch64-unknown-linux-gnu --release
```

Binary:
- `target/aarch64-unknown-linux-gnu/release/ventop-ai` (about 1.6 MB, stripped; the release archive is about 0.8 MB)

### Running Tests from Windows PowerShell
```powershell
wsl bash -c "cargo test"
wsl bash -c "cargo build --target aarch64-unknown-linux-gnu --release"
```

### Deploying to the Board (`scp`)
From the host:

```bash
# Copy binary to the target board
scp target/aarch64-unknown-linux-gnu/release/ventop-ai arduino@ventuno.local:~/ventop-ai

# Connect and install system-wide
ssh arduino@ventuno.local "chmod +x ~/ventop-ai && sudo install -m 755 ~/ventop-ai /usr/local/bin/ventop-ai"
```

### Profiling a Tick (`EDGETOP_PROF`)
Any build can report the CPU and wall time of each part of a tick (edgetop-core `prof` hook; off it costs one atomic load per section):

```bash
EDGETOP_PROF=1 EDGETOP_PROF_EVERY=1 ventop-ai --stream 1000 --duration 60 >/dev/null 2>prof.ndjson
python3 docs/experiments/tools/profsum.py prof.ndjson
```

`EDGETOP_PROF=<file>` writes to a file instead of stderr (use it for `--mcp`, where a tick is one request). Each dump is one JSON line with count, CPU µs and wall µs per nested section path.

### Mock Filesystem Tests (`fixture_tests.rs`)
These tests run on a mock filesystem, so they cover different kernel versions and device-tree configurations and do not depend on the host `/sys` or `/proc` layout:
- **Renumbered sysfs nodes**: arbitrary hwmon and thermal zone numbers (`hwmon99`, `thermal_zone42..88`).
- **Missing nodes & unprivileged debugfs**: fallback paths and `null`/unavailable values.
- **Daemon-only FastRPC**: Qualcomm system daemons (`cdsprpcd`, `adsprpcd`) are never classified as AI workloads or VRAM consumers.
- **High idle power**: activity stays `Idle` without an active client process, even at high board power.
- **GLINK IRQ**: the CDSP mailbox interrupt is identified in multi-line IRQ files.
- **CPU percentages**: the interval CPU categories sum to 100.0%.

---

## 8. Permissions & On-Target Setup

`ventop-ai` runs unprivileged by default and uses fallback discovery paths where an interface is restricted.

### Feature Access Matrix

| Subsystem / Metric | Unprivileged (`arduino`/`debian`) | Elevated / `sudo` | Fallback Behavior when Unprivileged |
|---|:---:|:---:|---|
| **CPU Loads, Governors & Frequencies** | Full | Full | Direct sysfs read (`/sys/devices/system/cpu/`) |
| **Adreno GPU devfreq & Governor** | Full | Full | Direct sysfs read (`/sys/class/devfreq/`) |
| **INA232 Power & EMC2305 Fan** | Full | Full | Direct hwmon read (`/sys/class/hwmon/`) |
| **48-Zone TSENS Thermals** | Full | Full | Direct thermal zone read (`/sys/class/thermal/`) |
| **CAN-FD Network State** | Full | Full | Direct sysfs read (`/sys/class/net/can*/`) |
| **Storage Drives, NVMe Temperature & PCIe Link** | Full | Full | Direct sysfs, hwmon and `/proc/mounts` reads; no SMART log (`/dev/nvme0` is root-only) |
| **STM32H5 Serial Bridge** | Requires `dialout` | Full | Displays `Disconnected` if `/dev/ttySTM0` cannot be opened |
| **`arduino-router` Socket** | Full | Full | Connects or detects listening socket state |
| **NPU FastRPC Process Scan** | Same-user / Cmdline | Full | Falls back to cmdline signature if `/proc/<pid>/fd` is restricted |
| **NPU DMA-BUF VRAM** | Process RSS fallback | Exact Kernel VRAM | Reports client RSS if debugfs (`/sys/kernel/debug/...`) is restricted |

### User Groups (One-Time)

Give your user access to the serial bridge and FastRPC device nodes:

```bash
# Add current user to dialout and fastrpc groups
sudo usermod -aG dialout,fastrpc $USER
```
*(Log out and back in for group changes to take effect).*

### Exact DMA-BUF VRAM Without Root (Optional)

By default, Linux restricts `/sys/kernel/debug` (`debugfs`) to root (`mode=0700`). To allow unprivileged reads of `/sys/kernel/debug/dma_buf/bufinfo`:

```bash
# Option A: Remount debugfs with readable permissions
sudo mount -o remount,mode=755 /sys/kernel/debug

# Option B: Grant capabilities directly to the compiled binary
sudo setcap cap_sys_admin,cap_sys_ptrace+ep /usr/local/bin/ventop-ai
```

Or run `sudo ventop-ai` for VRAM benchmark sessions.

### Optional Board Tuning: I2C Autosuspend Delay

This is a system setting, not a ventop-ai option. ventop-ai never changes it. The INA232 power
monitor is on the GENI I2C controller `a90000.i2c`. By default the kernel suspends this controller
250 ms after each transfer, so at 1 s polling every collect first waits for the controller to
resume. A longer delay keeps it resumed between collects:

```bash
P=/sys/devices/platform/soc@0/ac0000.geniqup/a90000.i2c/power/autosuspend_delay_ms
cat $P                      # default: 250
echo 1500 | sudo tee $P     # keep the controller resumed for 1.5 s
echo 250 | sudo tee $P      # restore the default
```

- Effect: MCP diagnostics about 3.4 ms faster when pinned to a big core and about 4.9 ms faster on
  a little core. This is wall time only; process CPU time did not change beyond noise. Measured
  on one board, in 2 rounds.
- It helps only when you poll every 1.5 s or faster.
- Cost: the controller stays active 100 % of the time instead of about 32 %. The extra power was
  below what the INA232 can resolve (less than about 20-40 mW).
- The same bus also has the Type-C controller, the HDMI bridge and the audio codec on it.
- The value is not kept after a reboot.

---

## 9. Contributing

Contributions are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for the `inbound = outbound` MIT licensing policy, coding standards (such as zero-allocation sysfs file descriptor caching via `FileCache`) and PR checklists.

---

## 10. License, Prior Art & Acknowledgments

`ventop-ai` is open-source software released under `MIT AND BSD-3-Clause` (MIT License for original work, BSD 3-Clause for ported prior-art portions).

### Upstream Prior Art
Portions of this codebase were ported or derived from [`rktop`](https://github.com/ajokela/rktop) (Rockchip SoC monitor), originally created by Alex Jokela and contributors under the BSD 3-Clause License.

For project lineage, TASL metadata, the module-by-module provenance table, the verbatim upstream BSD 3-Clause license text and third-party crate notices, see **[ATTRIBUTION.md](ATTRIBUTION.md)** and **[LICENSE](LICENSE)**.
