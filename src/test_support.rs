// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

//! Test-only support: golden files, a text dump of a ratatui `TestBackend` buffer, a fake sysfs
//! root, and a fixture snapshot with every field set.
//!
//! Golden files live in `tests/fixtures/golden/<name>.txt`. Tests compare against them by
//! default. Set `UPDATE_GOLDENS=1` to rewrite them: do that only in the commit that creates a
//! golden, or in a commit that changes the output on purpose, and name the rewritten goldens in
//! its message. With the switch, a golden whose content changes (or a new one) is written and its
//! test fails, naming the file, so the run lists every rewritten golden; an unchanged golden is
//! not written and its test passes. Run the tests again without the switch to check. Trailing
//! whitespace is trimmed from every line on both sides (the repository's
//! `.editorconfig` trims it from files), so it is not part of what a golden pins.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use edgetop_core::inference::LlamaEngineMetrics;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::text::Span;
use ratatui::{Frame, Terminal};
use tempfile::TempDir;

use crate::action_brain::{ActionBrainSnapshot, CanBusStatus};
use crate::diagnostics::AiDiagnostics;
use crate::hardware::{
    AdrenoGpuMetrics, CpuCluster, DriveMount, DriveSnapshot, HardwarePowerFan,
    MemoryTransferMetrics, NetInterfaceMetrics, NetworkSnapshot, PcieLink, PlatformRunFacts,
    StorageSnapshot, VentunoThermals,
};
use crate::hexagon::thermals::NspSiliconThermals;
use crate::hexagon::{FastRpcProcess, HexagonNpuSnapshot};
use crate::snapshot::{
    CpuSnapshot, HostInfo, MemorySnapshot, ProcessLifecycleEvent, StatsSnapshot, VentopSnapshot,
};
use crate::sysinfo_ext::{ProcessAffinityProfile, ThreadPlacement, ZramInfo};

// ---------------------------------------------------------------------------------------------
// Golden files

fn golden_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/golden")
        .join(format!("{name}.txt"))
}

/// Every line with trailing whitespace (and any `\r`) removed, each ending in `\n`.
fn trim_line_ends(text: &str) -> String {
    text.lines()
        .map(|line| format!("{}\n", line.trim_end()))
        .collect()
}

/// Compare `actual` with the golden file `name`, or rewrite the file when `UPDATE_GOLDENS=1`.
pub(crate) fn assert_golden(name: &str, actual: &str) {
    let update = std::env::var("UPDATE_GOLDENS").as_deref() == Ok("1");
    check_golden(&golden_path(name), actual, update);
}

/// [`assert_golden`] for one file, with the `UPDATE_GOLDENS` switch as `update`.
fn check_golden(path: &Path, actual: &str, update: bool) {
    let actual = trim_line_ends(actual);
    let expected = fs::read_to_string(path).ok().map(|e| trim_line_ends(&e));
    if expected.as_deref() == Some(actual.as_str()) {
        return;
    }
    if update {
        fs::create_dir_all(path.parent().expect("golden dir")).expect("create golden dir");
        fs::write(path, &actual).expect("write golden");
        let what = if expected.is_some() {
            "rewritten"
        } else {
            "created"
        };
        panic!(
            "golden {} {what} (UPDATE_GOLDENS=1): check it with git diff, then run the tests \
             again without UPDATE_GOLDENS",
            path.display()
        );
    }
    let Some(expected) = expected else {
        panic!(
            "golden file {} is missing: run this test with UPDATE_GOLDENS=1 to create it",
            path.display()
        );
    };
    let mut exp_lines = expected.lines();
    let mut act_lines = actual.lines();
    let mut line = 1;
    loop {
        let (e, a) = (exp_lines.next(), act_lines.next());
        if e != a {
            panic!(
                "output differs from golden {} at line {line}:\n  expected: {e:?}\n  actual:   \
                 {a:?}\nRewrite it with UPDATE_GOLDENS=1 only if the change is intended.",
                path.display()
            );
        }
        if e.is_none() {
            panic!(
                "output differs from golden {} (line endings)",
                path.display()
            );
        }
        line += 1;
    }
}

/// Poison `mutex`: a thread takes the lock and panics while holding it.
pub(crate) fn poison_mutex<T: Send>(mutex: &'static std::sync::Mutex<T>) {
    let _ = std::thread::spawn(move || {
        let _guard = mutex.lock().unwrap_or_else(|e| e.into_inner());
        panic!("poisoning the mutex on purpose");
    })
    .join();
    assert!(mutex.is_poisoned());
}

// ---------------------------------------------------------------------------------------------
// TestBackend buffer dump

/// Render `draw` into a `width` x `height` test terminal and return the buffer as text.
pub(crate) fn render_to_text(width: u16, height: u16, draw: impl FnOnce(&mut Frame)) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test terminal");
    terminal.draw(draw).expect("draw");
    buffer_to_text(terminal.backend().buffer())
}

fn style_name(fg: Color, bg: Color, modifier: Modifier) -> String {
    let mut s = format!("{fg:?}");
    if bg != Color::Reset {
        write!(s, " on {bg:?}").unwrap();
    }
    if !modifier.is_empty() {
        write!(s, " {modifier:?}").unwrap();
    }
    s
}

/// One row of the buffer as (symbol, style) per column. A cell hidden by the double-width
/// symbol before it (ratatui resets it to a space) gets an empty symbol and that symbol's style,
/// as a terminal shows it.
fn row_cells(buf: &Buffer, y: u16) -> Vec<(&str, String)> {
    let area = buf.area;
    let mut cells = Vec::with_capacity(usize::from(area.width));
    let mut hidden = 0usize;
    let mut covering_style = String::new();
    for x in area.left()..area.right() {
        let cell = &buf[(x, y)];
        if hidden > 0 {
            hidden -= 1;
            cells.push(("", covering_style.clone()));
            continue;
        }
        let style = style_name(cell.fg, cell.bg, cell.modifier);
        hidden = Span::raw(cell.symbol()).width().saturating_sub(1);
        covering_style.clone_from(&style);
        cells.push((cell.symbol(), style));
    }
    cells
}

/// The buffer as text: one line per row with the symbols (trailing spaces trimmed), then one
/// line per row that holds text, with runs of equal style (`x0-x1 Style`, in columns). Runs of
/// blank cells are left out, so a color change on a blank cell does not show.
pub(crate) fn buffer_to_text(buf: &Buffer) -> String {
    let area = buf.area;
    let rows: Vec<Vec<(&str, String)>> = (area.top()..area.bottom())
        .map(|y| row_cells(buf, y))
        .collect();
    let mut text = String::new();
    for cells in &rows {
        let row: String = cells.iter().map(|(symbol, _)| *symbol).collect();
        writeln!(text, "{}", row.trim_end()).unwrap();
    }
    text.push_str("--- styles\n");
    for (y, cells) in rows.iter().enumerate() {
        let mut runs: Vec<String> = Vec::new();
        let mut x = 0;
        while x < cells.len() {
            let (start, style) = (x, &cells[x].1);
            let mut has_text = false;
            while x < cells.len() && cells[x].1 == *style {
                has_text |= !cells[x].0.trim().is_empty();
                x += 1;
            }
            if has_text {
                runs.push(format!("{}-{} {style}", start, x - 1));
            }
        }
        if !runs.is_empty() {
            writeln!(text, "{y:>2}: {}", runs.join(", ")).unwrap();
        }
    }
    text
}

// ---------------------------------------------------------------------------------------------
// Fake sysfs root

/// A temporary sysfs root with the nodes the one-shot text and the memory panel read live:
/// per-core `cpuinfo_max_freq` (Silver 0-3, Gold 4-5, Prime 6-7, as on the QCS8275) and zram0.
/// Use it with `crate::file_cache::EnvGuard::set_root(root.path())`.
pub(crate) fn fixture_sysfs_root() -> TempDir {
    let root = TempDir::new().expect("temp sysfs root");
    for core in 0..8u32 {
        let dir = root
            .path()
            .join(format!("sys/devices/system/cpu/cpu{core}/cpufreq"));
        fs::create_dir_all(&dir).unwrap();
        let khz = match core {
            0..=3 => 1_958_400,
            4..=5 => 2_112_000,
            _ => 2_361_600,
        };
        fs::write(dir.join("cpuinfo_max_freq"), format!("{khz}\n")).unwrap();
    }
    let zram = root.path().join("sys/block/zram0");
    fs::create_dir_all(&zram).unwrap();
    for (file, value) in [
        ("orig_data_size", 536_870_912u64),
        ("compr_data_size", 134_217_728),
        ("mem_used_total", 150_994_944),
        ("disksize", 8_589_934_592),
    ] {
        fs::write(zram.join(file), format!("{value}\n")).unwrap();
    }
    root
}

// ---------------------------------------------------------------------------------------------
// Fixture snapshot

/// The engine state of the single llama-server process in [`fixture_hexagon`].
#[derive(Clone, Copy, Debug)]
pub(crate) enum EngineFixture {
    /// Decoding: `slot_state` "generating_tokens".
    Generating,
    /// Prefill: `slot_state` "processing_prompt".
    Prompt,
    /// Idle with a latched decode speed from 2 s ago.
    IdleLatched,
    /// No process on the NPU.
    NoProcess,
    /// Two processes: one decoding, one idle with no engine metrics.
    Two,
}

fn engine_metrics(slot_state: &str) -> LlamaEngineMetrics {
    let generating = slot_state == "generating_tokens";
    let prompt = slot_state == "processing_prompt";
    LlamaEngineMetrics {
        slot_state: slot_state.to_string(),
        prompt_tokens: 412,
        prompt_tokens_processed: if prompt { 256 } else { 412 },
        prompt_tokens_cached: 64,
        tokens_decoded: if generating { 87 } else { 0 },
        prompt_tokens_per_sec: if prompt { 318.4 } else { 0.0 },
        decode_tokens_per_sec: if generating { 14.6 } else { 0.0 },
        age_ms: Some(120),
        completed_task_tokens: Some(233),
        latched_decode_tps: Some(14.2),
        latched_prompt_tps: Some(305.7),
        seconds_since_active: Some(2),
    }
}

fn llama_process(pid: u32, slot_state: Option<&str>) -> FastRpcProcess {
    FastRpcProcess {
        pid,
        name: "llama-server".to_string(),
        cmdline: "llama-server -m /data/models/qwen2.5-1.5b-instruct-q4_0.gguf -t 4 -ngl 99 \
                  -fa on -c 2048 --port 8000"
            .to_string(),
        model_name: Some("qwen2.5-1.5b-instruct-q4_0".to_string()),
        model_path: Some("/data/models/qwen2.5-1.5b-instruct-q4_0.gguf".to_string()),
        model_size_mb: Some(1017),
        target_device: "HTP0".to_string(),
        n_threads: Some(4),
        n_gpu_layers: Some(99),
        flash_attn: true,
        context_size: Some(2048),
        port: Some(8000),
        rss_mb: 1384,
        device: "/dev/fastrpc-cdsp".to_string(),
        devices: vec!["/dev/fastrpc-cdsp".to_string()],
        polling_cpu_pct: 37.5,
        big_cores_cpu_pct: 31.2,
        little_cores_cpu_pct: 6.3,
        engine_metrics: slot_state.map(engine_metrics),
    }
}

/// The NPU with the given engine state.
pub(crate) fn fixture_hexagon(engine: EngineFixture) -> HexagonNpuSnapshot {
    let active_processes = match engine {
        EngineFixture::Generating => vec![llama_process(2412, Some("generating_tokens"))],
        EngineFixture::Prompt => vec![llama_process(2412, Some("processing_prompt"))],
        EngineFixture::IdleLatched => vec![llama_process(2412, Some("idle"))],
        EngineFixture::NoProcess => Vec::new(),
        EngineFixture::Two => vec![
            llama_process(2412, Some("generating_tokens")),
            llama_process(2577, None),
        ],
    };
    let busy = matches!(
        engine,
        EngineFixture::Generating | EngineFixture::Prompt | EngineFixture::Two
    );
    HexagonNpuSnapshot {
        is_available: true,
        remoteproc_state: "running".to_string(),
        active_processes,
        dma_buf_allocated_mb: Some(1536),
        vram_allocated_mb: Some(1402),
        vram_is_estimated: false,
        glink_interrupts_per_sec: Some(842),
        activity_status: if busy { "Active" } else { "Idle" },
        activity_source: "engine_slots",
        polling_cpu_pct: 37.5,
        power_above_idle_w: if busy { 3.4 } else { 0.2 },
        power_idle_baseline_w: 11.3,
        throttle_level: Some(0),
        silicon_thermals: NspSiliconThermals {
            core_vector_celsius: Some(58),
            matrix_hmx_celsius: Some(61),
            vtcm_sram_celsius: Some(56),
            peak_celsius: Some(61),
        },
        ..HexagonNpuSnapshot::default()
    }
}

pub(crate) fn fixture_gpu() -> AdrenoGpuMetrics {
    AdrenoGpuMetrics {
        cur_freq_mhz: Some(479),
        governor: Some("msm-adreno-tz".to_string()),
        available_frequencies_mhz: vec![877, 780, 676, 571, 479],
        duty_cycle_pct: Some(12.5),
        vram_used_mb: Some(96),
    }
}

pub(crate) fn fixture_action_brain() -> ActionBrainSnapshot {
    ActionBrainSnapshot {
        is_available: true,
        mcu_model: "STM32H5F5 (Cortex-M33 @ 250 MHz)",
        rtos: "Zephyr RTOS",
        serial_device: "/dev/ttySTM0".to_string(),
        baudrate: 115_200,
        router_socket_active: true,
        can_interfaces: vec![
            CanBusStatus {
                name: "can0".to_string(),
                is_up: true,
                rx_bytes: 18_432,
                tx_bytes: 9_216,
            },
            CanBusStatus {
                name: "can1".to_string(),
                is_up: false,
                rx_bytes: 0,
                tx_bytes: 0,
            },
        ],
    }
}

pub(crate) fn fixture_thermals() -> VentunoThermals {
    VentunoThermals {
        cpu_gold_celsius: Some(52),
        cpu_silver_celsius: Some(47),
        gpu_celsius: Some(45),
        npu_nsp_celsius: Some(58),
        ram_celsius: Some(44),
        pmic_board_celsius: Some(39),
        raw_zones: HashMap::from([("cpu-0-0-0".to_string(), 47)]),
    }
}

pub(crate) fn fixture_power_fan() -> HardwarePowerFan {
    HardwarePowerFan {
        fan_rpm: Some(3120),
        fan_device: Some("emc2305".to_string()),
        board_power_watts: Some(14.7),
        idle_baseline_watts: 11.3,
        power_above_idle_watts: 3.4,
        board_voltage_v: Some(12.06),
        board_current_a: Some(1.22),
        power_device: Some("ina232".to_string()),
    }
}

pub(crate) fn fixture_transfers() -> MemoryTransferMetrics {
    MemoryTransferMetrics {
        pgpgin_kb_total: 4_812_336,
        pgpgout_kb_total: 1_204_480,
        pgfault_total: 98_311_204,
        pgmajfault_total: 18_422,
        page_in_bytes_per_sec: 2_097_152.0,
        page_out_bytes_per_sec: 524_288.0,
        page_faults_per_sec: 1_840.0,
        major_faults_per_sec: 2.0,
        psi_cpu_some_avg10: Some(1.25),
        psi_mem_some_avg10: Some(0.0),
        psi_io_some_avg10: Some(0.42),
        icc_mem_noc_avg_kbps: Some(3_145_728),
        icc_mem_noc_peak_kbps: Some(6_291_456),
        icc_cpu_l3_peak_kbps: Some(4_194_304),
    }
}

fn mount(mount_point: &str, partition: &str, total: u64, used: u64) -> DriveMount {
    DriveMount {
        mount_point: mount_point.to_string(),
        partition: partition.to_string(),
        fs_type: "ext4".to_string(),
        total_bytes: total,
        used_bytes: used,
        available_bytes: total - used,
        used_pct: (used as f64 * 100.0 / total as f64) as f32,
    }
}

/// Storage with an eMMC root drive and an NVMe data drive at `/data`.
pub(crate) fn fixture_storage() -> StorageSnapshot {
    const GIB: u64 = 1 << 30;
    let emmc = DriveSnapshot {
        device: "mmcblk0".to_string(),
        kind: "emmc".to_string(),
        model: Some("DG4064".to_string()),
        capacity_bytes: 58 * GIB,
        mounts: vec![mount("/", "mmcblk0p68", 52 * GIB, 21 * GIB)],
        read_bytes_per_sec: 131_072.0,
        write_bytes_per_sec: 65_536.0,
        read_iops: 12.0,
        write_iops: 6.0,
        util_pct: 1.5,
        ..DriveSnapshot::default()
    };
    let nvme = DriveSnapshot {
        device: "nvme0n1".to_string(),
        kind: "nvme".to_string(),
        model: Some("Viper VP4000M 500GB".to_string()),
        capacity_bytes: 465 * GIB,
        mounts: vec![mount("/data", "nvme0n1p1", 458 * GIB, 37 * GIB)],
        read_bytes_per_sec: 1_048_576.0,
        write_bytes_per_sec: 0.0,
        read_iops: 64.0,
        write_iops: 0.0,
        util_pct: 3.0,
        firmware: Some("VP4M1.0".to_string()),
        temp_c: Some(41.0),
        temp_max_c: Some(83.0),
        temp_crit_c: Some(85.0),
        pcie_link: Some(PcieLink {
            speed: "8.0 GT/s".to_string(),
            width: 4,
            max_speed: "16.0 GT/s".to_string(),
            max_width: 4,
            degraded: false,
        }),
    };
    StorageSnapshot {
        primary_device: "mmcblk0".to_string(),
        device_capacity_bytes: 58 * GIB,
        root_total_bytes: 52 * GIB,
        root_used_bytes: 21 * GIB,
        root_available_bytes: 31 * GIB,
        root_used_pct: 40.4,
        emmc_life_time: Some("0x01 0x01".to_string()),
        emmc_pre_eol_info: Some("0x01".to_string()),
        reads_completed: 1_204_811,
        writes_completed: 806_224,
        read_bytes_total: 38_654_705_664,
        write_bytes_total: 21_474_836_480,
        io_in_flight: 0,
        io_ticks_ms: 2_118_400,
        read_bytes_per_sec: 131_072.0,
        write_bytes_per_sec: 65_536.0,
        read_iops: 12.0,
        write_iops: 6.0,
        util_pct: 1.5,
        drives: vec![emmc, nvme],
    }
}

fn interface(name: &str, kind: &'static str, is_up: bool) -> NetInterfaceMetrics {
    let wlan = kind == "wlan";
    NetInterfaceMetrics {
        name: name.to_string(),
        kind,
        is_up,
        speed_mbps: if wlan { None } else { Some(1000) },
        rx_bytes: 1_073_741_824,
        tx_bytes: 268_435_456,
        rx_packets: 812_004,
        tx_packets: 402_117,
        rx_errors: 0,
        tx_errors: 0,
        rx_dropped: 3,
        tx_dropped: 0,
        rx_bytes_per_sec: if is_up { 24_576.0 } else { 0.0 },
        tx_bytes_per_sec: if is_up { 8_192.0 } else { 0.0 },
        link_quality: wlan.then_some(57),
        signal_dbm: wlan.then_some(-53),
        noise_dbm: wlan.then_some(-92),
    }
}

pub(crate) fn fixture_network() -> NetworkSnapshot {
    let eth = interface("end0", "ethernet", true);
    let wlan = interface("wlan0", "wlan", true);
    NetworkSnapshot {
        ethernet: Some(eth.clone()),
        wlan: Some(wlan.clone()),
        interfaces: vec![eth, wlan],
    }
}

fn fixture_run_facts() -> &'static PlatformRunFacts {
    static FACTS: OnceLock<PlatformRunFacts> = OnceLock::new();
    FACTS.get_or_init(|| PlatformRunFacts {
        build_hash: "0000000",
        tool_version: "0.0.0-fixture",
        kernel_version: "6.6.52-qli-1.3".to_string(),
        fastrpc_package_version: Some("1.0.3".to_string()),
        firmware_dragonwing_version: Some("1.2".to_string()),
        firmware_linux_version: Some("20240709".to_string()),
    })
}

fn cluster(name: &'static str, cores: Vec<u32>, max: u32, cur: u32, load: f32) -> CpuCluster {
    CpuCluster {
        name,
        architecture: if name == "Silver" {
            "Cortex-A55"
        } else {
            "Cortex-A78C"
        },
        cores,
        min_freq_mhz: 300,
        max_freq_mhz: max,
        cur_freq_mhz: cur,
        governor: "schedutil".to_string(),
        load_pct: load,
    }
}

/// A full snapshot: every field set, every `Option` `Some`, every list non-empty.
pub(crate) fn fixture_snapshot() -> VentopSnapshot {
    let per_core_pct = vec![12.0, 8.5, 15.25, 9.0, 42.0, 38.5, 61.0, 55.75];
    VentopSnapshot {
        timestamp_unix: 1_766_052_000,
        timestamp_unix_ms: 1_766_052_000_000,
        interval_ms: Some(1000.0),
        marker: Some("fixture".to_string()),
        run_facts: fixture_run_facts(),
        host: HostInfo {
            board: "Arduino Ventuno Q".to_string(),
            soc: "Qualcomm QCS8275".to_string(),
            hostname: "ventuno-fixture".to_string(),
            kernel: "6.6.52-qli-1.3".to_string(),
            architecture: "aarch64".to_string(),
            nsp_tops: 40,
            mcu_coprocessor: "STM32H5F5".to_string(),
        },
        cpu: CpuSnapshot {
            total_load_pct: 30.25,
            big_cluster_load_pct: 49.3,
            little_cluster_load_pct: 11.2,
            per_core_pct,
            per_core_freq_mhz: vec![1958, 1958, 1958, 1958, 2112, 2112, 2361, 2361],
            clusters: vec![
                cluster("Silver", vec![0, 1, 2, 3], 1958, 1958, 11.2),
                cluster("Gold", vec![4, 5], 2112, 2112, 40.25),
                cluster("Prime", vec![6, 7], 2361, 2361, 58.4),
            ],
            user_pct: 21.5,
            system_pct: 6.25,
            iowait_pct: 0.5,
            idle_pct: 71.75,
        },
        memory: MemorySnapshot {
            total_bytes: 16_106_127_360,
            used_bytes: 5_368_709_120,
            available_bytes: 10_737_418_240,
            free_bytes: 8_589_934_592,
            swap_total_bytes: 8_589_934_592,
            swap_used_bytes: 150_994_944,
            zram: Some(ZramInfo {
                orig_data_size: 536_870_912,
                compr_data_size: 134_217_728,
                used: 150_994_944,
                limit: 8_589_934_592,
            }),
            transfers: Some(fixture_transfers()),
        },
        gpu: fixture_gpu(),
        hexagon_npu: fixture_hexagon(EngineFixture::Generating),
        action_brain: fixture_action_brain(),
        thermals: fixture_thermals(),
        power_fan: fixture_power_fan(),
        storage: fixture_storage(),
        network: fixture_network(),
        ai_diagnostics: AiDiagnostics {
            health_status: "Healthy".to_string(),
            active_bottlenecks: vec!["NPU decode bound".to_string()],
            npu_status: "Active (14.6 tok/s)".to_string(),
            thermal_headroom_c: Some(43),
            power_efficiency: Some("4.3 tok/s per W above idle".to_string()),
            summary: "Inference running on the NPU within thermal limits.".to_string(),
            recommendations: vec!["No action needed.".to_string()],
        },
        stats: StatsSnapshot {
            uptime_secs: 93_784,
            load_avg_1m: 1.42,
            load_avg_5m: 1.18,
            load_avg_15m: 0.96,
        },
        tracked_processes: Some(vec![ProcessAffinityProfile {
            pid: 2412,
            name: "llama-server".to_string(),
            cmdline: "llama-server -m /data/models/qwen2.5-1.5b-instruct-q4_0.gguf".to_string(),
            cpu_pct: 37.5,
            big_cores_cpu_pct: 31.2,
            little_cores_cpu_pct: 6.3,
            rss_bytes: 1_451_229_184,
            rss_mb: 1384,
            thread_count: 2,
            little_cores_count: 1,
            big_cores_count: 1,
            core_distribution: HashMap::from([("Prime".to_string(), 1), ("Silv".to_string(), 1)]),
            threads: vec![
                ThreadPlacement {
                    tid: 2412,
                    name: "llama-server".to_string(),
                    cpu_core: 6,
                },
                ThreadPlacement {
                    tid: 2419,
                    name: "llama-worker".to_string(),
                    cpu_core: 2,
                },
            ],
        }]),
        events: vec![ProcessLifecycleEvent {
            event: "started",
            pid: 2412,
            name: "llama-server".to_string(),
            timestamp_unix_ms: 1_766_051_990_000,
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The panic message of `f`, which must panic.
    fn panic_message(f: impl FnOnce() + std::panic::UnwindSafe) -> String {
        let err = std::panic::catch_unwind(f).expect_err("must panic");
        err.downcast_ref::<String>().cloned().unwrap_or_default()
    }

    #[test]
    fn test_missing_golden_names_the_update_switch() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("missing.txt");
        let msg = panic_message(|| check_golden(&path, "x", false));
        assert!(msg.contains("UPDATE_GOLDENS=1"), "message: {msg}");
    }

    #[test]
    fn test_update_mode_writes_only_a_changed_golden_and_fails() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("golden.txt");

        let msg = panic_message(|| check_golden(&path, "a  \n", true));
        assert!(msg.contains("created"), "message: {msg}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "a\n");

        // Unchanged content passes in both modes; trailing whitespace is not compared.
        check_golden(&path, "a\n", true);
        check_golden(&path, "a \n", false);

        let msg = panic_message(|| check_golden(&path, "b\n", true));
        assert!(msg.contains("rewritten"), "message: {msg}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "b\n");
        check_golden(&path, "b\n", false);
    }

    #[test]
    fn test_fixture_snapshot_serializes_every_top_level_field() {
        let value = serde_json::to_value(fixture_snapshot()).expect("serialize fixture");
        let keys = value.as_object().expect("object").len();
        // 19 fields in VentopSnapshot; the optional ones are skipped when None.
        assert_eq!(
            keys,
            19,
            "a None field was skipped: {:?}",
            value.as_object().unwrap().keys()
        );
    }

    #[test]
    fn test_buffer_to_text_lists_rows_and_styled_runs() {
        use ratatui::style::Style;
        use ratatui::text::Span;
        let text = render_to_text(8, 1, |f| {
            f.render_widget(
                Span::styled("ab", Style::default().fg(Color::Cyan)),
                f.area(),
            );
        });
        assert_eq!(text, "ab\n--- styles\n 0: 0-1 Cyan\n");
    }

    #[test]
    fn test_buffer_to_text_skips_the_cell_a_wide_glyph_hides() {
        use ratatui::style::Style;
        let text = render_to_text(8, 1, |f| {
            f.render_widget(
                Span::styled("⚡x", Style::default().fg(Color::Green)),
                f.area(),
            );
        });
        assert_eq!(text, "⚡x\n--- styles\n 0: 0-2 Green\n");
    }
}
