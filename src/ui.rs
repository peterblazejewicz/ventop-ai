// SPDX-License-Identifier: BSD-3-Clause AND MIT
// Portions Copyright (c) 2025 Alex Jokela and contributors (BSD-3-Clause)
// Portions Copyright (c) 2026 Piotr Błażejewicz and contributors (MIT)

use edgetop_core::inference::LlamaEngineMetrics;
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Row, Table},
    Frame,
};
use sysinfo::System;

use crate::action_brain::ActionBrainSnapshot;
use crate::hardware::{
    AdrenoGpuMetrics, CpuCluster, DriveSnapshot, HardwarePowerFan, MemoryTransferMetrics,
    NetInterfaceMetrics, NetworkSnapshot, StorageSnapshot, VentunoThermals,
};
use crate::hexagon::{FastRpcProcess, HexagonNpuSnapshot};
use crate::sysinfo_ext::{get_zram_info, ProcessInfo, ProcessSortMode};

pub struct UiState {
    pub process_sort: ProcessSortMode,
    pub process_filter: String,
    pub filter_mode: bool,
    pub scroll_offset: usize,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            process_sort: ProcessSortMode::CpuDesc,
            process_filter: String::new(),
            filter_mode: false,
            scroll_offset: 0,
        }
    }
}

impl UiState {
    /// The processes the table shows: all of them for an empty filter, otherwise those whose
    /// name contains the filter, compared without case.
    pub fn visible<'a>(
        &self,
        processes: &'a [ProcessInfo],
    ) -> impl Iterator<Item = &'a ProcessInfo> + 'a {
        let filter = self.process_filter.to_lowercase();
        processes
            .iter()
            .filter(move |p| filter.is_empty() || p.name.to_lowercase().contains(&filter))
    }
}

/// The data of one TUI frame, read once per tick by `run_tui`.
pub struct TuiData {
    pub clusters: Vec<CpuCluster>,
    /// Per-core frequencies; no panel shows them.
    pub cpu_freqs: Vec<u32>,
    pub gpu: AdrenoGpuMetrics,
    pub power_fan: HardwarePowerFan,
    pub thermals: VentunoThermals,
    pub hexagon: HexagonNpuSnapshot,
    pub action_brain: ActionBrainSnapshot,
    pub mem_transfers: MemoryTransferMetrics,
    pub storage: StorageSnapshot,
    pub network: NetworkSnapshot,
    pub top_processes: Vec<ProcessInfo>,
}

pub fn render_ui(
    frame: &mut Frame,
    sys: &System,
    ui_state: &UiState,
    data: &TuiData,
    uptime_secs: u64,
) {
    let TuiData {
        clusters,
        gpu,
        hexagon,
        action_brain,
        thermals,
        power_fan,
        mem_transfers,
        storage,
        network,
        top_processes,
        ..
    } = data;
    let size = frame.area();
    let extra_drive_rows = extra_drives(storage).count() as u16;

    // Main layout: Header, Top Grid (CPU & Dual Brain), Mid Grid (Memory/Storage & Power/Thermals/Net), Process Table
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),                    // Header
            Constraint::Length(12),                   // Top Grid (CPU + Dual Brain)
            Constraint::Length(6 + extra_drive_rows), // Mid Grid (Memory/Storage + Thermals/Power/Network)
            Constraint::Min(8),                       // Process table
            Constraint::Length(1),                    // Status / key help
        ])
        .split(size);

    render_header(frame, chunks[0], uptime_secs);
    render_top_grid(frame, chunks[1], sys, clusters, gpu, hexagon, action_brain);
    render_mid_grid(
        frame,
        chunks[2],
        sys,
        thermals,
        power_fan,
        mem_transfers,
        storage,
        network,
    );
    render_process_table(frame, chunks[3], top_processes, ui_state);
    render_footer(frame, chunks[4]);
}

/// Drives shown on their own TUI line: every drive except the primary (root) one, at most two.
fn extra_drives(storage: &StorageSnapshot) -> impl Iterator<Item = &DriveSnapshot> {
    storage
        .drives
        .iter()
        .filter(move |d| d.device != storage.primary_device)
        .take(2)
}

/// The line label for a drive kind (`storage.drives[].kind`), padded to one width.
fn drive_kind_label(kind: &str) -> &'static str {
    match kind {
        "nvme" => "NVMe Disk : ",
        "emmc" => "eMMC Disk : ",
        "sd" => "SD Card   : ",
        _ => "Disk      : ",
    }
}

/// One TUI line for a non-root drive: main mount and usage, NVMe temperature and a narrowed
/// PCIe link, then read/write rates.
fn drive_line(d: &DriveSnapshot, left_inner: usize) -> Line<'static> {
    let label = drive_kind_label(&d.kind);
    let gb = |b: u64| b as f64 / 1_073_741_824.0;
    let (usage, pct) = match d.mounts.first() {
        Some(m) => {
            let text = if left_inner < 54 {
                // Narrow: used share of the total only, so the rates still fit.
                format!(
                    "{} {:.0}%/{:.0}G ",
                    m.mount_point,
                    m.used_pct,
                    gb(m.total_bytes)
                )
            } else {
                let unit = if left_inner < 64 { "G" } else { "GB" };
                format!(
                    "{} {:.1}/{:.1}{} ({:.0}%) ",
                    m.mount_point,
                    gb(m.used_bytes),
                    gb(m.total_bytes),
                    unit,
                    m.used_pct
                )
            };
            (text, m.used_pct)
        }
        None => (
            format!("{} {:.0}G not mounted ", d.device, gb(d.capacity_bytes)),
            0.0,
        ),
    };
    let mut spans = vec![
        Span::styled(label, Style::default().fg(Color::Cyan)),
        Span::styled(
            usage,
            Style::default().fg(if pct >= 90.0 {
                Color::LightRed
            } else {
                Color::White
            }),
        ),
    ];
    if let Some(t) = d.temp_c {
        let col = match d.temp_max_c {
            Some(max) if t >= max => Color::LightRed,
            Some(max) if t >= max - 10.0 => Color::Yellow,
            _ => Color::White,
        };
        spans.push(Span::styled(
            format!("{:.0}C ", t),
            Style::default().fg(col),
        ));
    }
    if let Some(link) = d.pcie_link.as_ref().filter(|l| l.degraded) {
        spans.push(Span::styled(
            if left_inner < 64 {
                format!("x{}/{} ", link.width, link.max_width)
            } else {
                format!("PCIe x{}/{} ", link.width, link.max_width)
            },
            Style::default().fg(Color::LightRed),
        ));
    }
    let mb = |b: f64| b / 1_048_576.0;
    spans.push(Span::styled(
        if left_inner < 54 {
            format!(
                "| R:{:.0} W:{:.0}M/s",
                mb(d.read_bytes_per_sec),
                mb(d.write_bytes_per_sec)
            )
        } else if left_inner < 64 {
            format!(
                "| R:{:.1} W:{:.1}M/s",
                mb(d.read_bytes_per_sec),
                mb(d.write_bytes_per_sec)
            )
        } else {
            format!(
                "| R:{:.1} W:{:.1}MB/s (Util:{:.0}%)",
                mb(d.read_bytes_per_sec),
                mb(d.write_bytes_per_sec),
                d.util_pct
            )
        },
        Style::default().fg(Color::DarkGray),
    ));
    Line::from(spans)
}

fn render_header(frame: &mut Frame, area: Rect, uptime_secs: u64) {
    let hours = uptime_secs / 3600;
    let mins = (uptime_secs % 3600) / 60;
    let secs = uptime_secs % 60;
    let load = System::load_average();
    let compact = area.width < 122;

    let mut spans = vec![
        Span::styled(
            " VENTOP-AI ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if compact {
                " Ventuno Q "
            } else {
                "  Arduino Ventuno Q "
            },
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if compact {
                "[QCS8275 + STM32H5]"
            } else {
                "[Qualcomm Snapdragon QCS8275 + STM32H5]"
            },
            Style::default().fg(Color::Yellow),
        ),
        Span::raw(" | "),
        Span::styled(
            format!(
                "{}: {:02}:{:02}:{:02}",
                if compact { "Up" } else { "Uptime" },
                hours,
                mins,
                secs
            ),
            Style::default().fg(Color::Green),
        ),
        Span::raw(" | "),
        Span::styled(
            format!("Load: {:.2} {:.2} {:.2}", load.one, load.five, load.fifteen),
            Style::default().fg(Color::Cyan),
        ),
    ];

    if area.width >= 102 {
        spans.push(Span::raw(" | "));
        spans.push(Span::styled(
            if compact {
                "DUAL-BRAIN"
            } else {
                "DUAL-BRAIN EDGE AI"
            },
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        ));
    }

    let header_text = vec![Line::from(spans)];

    let header = Paragraph::new(header_text).block(
        Block::default()
            .borders(Borders::ALL)
            .style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(header, area);
}

fn render_top_grid(
    frame: &mut Frame,
    area: Rect,
    sys: &System,
    clusters: &[CpuCluster],
    gpu: &AdrenoGpuMetrics,
    hexagon: &HexagonNpuSnapshot,
    action_brain: &ActionBrainSnapshot,
) {
    let top_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(42), // CPU & Clusters
            Constraint::Percentage(58), // Dual-Brain (Hexagon NPU + STM32H5)
        ])
        .split(area);

    render_cpu_panel(frame, top_cols[0], sys, clusters);
    render_dual_brain_panel(frame, top_cols[1], gpu, hexagon, action_brain);
}

fn render_cpu_panel(frame: &mut Frame, area: Rect, sys: &System, clusters: &[CpuCluster]) {
    let cpus = sys.cpus();
    let total_cpu = if !cpus.is_empty() {
        cpus.iter().map(|c| c.cpu_usage()).sum::<f32>() / cpus.len() as f32
    } else {
        0.0
    };

    let inner_width = area.width.saturating_sub(2) as usize;
    let compact = inner_width < 54;
    let mut lines = Vec::new();

    // Total CPU bar
    let bar_width: usize = if inner_width < 44 { 16 } else { 20 };
    let filled = ((total_cpu / 100.0) * bar_width as f32).round() as usize;
    let empty = bar_width.saturating_sub(filled);
    let bar = format!("[{}{}]", "#".repeat(filled), "-".repeat(empty));

    lines.push(Line::from(vec![
        Span::styled(
            "Total CPU: ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:5.1}% ", total_cpu),
            Style::default().fg(if total_cpu > 80.0 {
                Color::Red
            } else {
                Color::Green
            }),
        ),
        Span::styled(bar, Style::default().fg(Color::Cyan)),
    ]));

    // Cluster frequencies
    for cluster in clusters {
        let (label, col) = match cluster.name {
            name if name.contains("Gold") => (
                if inner_width < 42 {
                    "Gold (A78C): "
                } else {
                    "Gold (A78C) : "
                },
                Color::LightYellow,
            ),
            name if name.contains("Prime") => (
                if inner_width < 42 {
                    "Prime(A78C): "
                } else {
                    "Prime (A78C): "
                },
                Color::LightRed,
            ),
            _ => (
                if inner_width < 42 {
                    "Silv (A55) : "
                } else {
                    "Silver (A55): "
                },
                Color::LightGreen,
            ),
        };

        let load_str = if compact {
            format!("{:2.0}%", cluster.load_pct)
        } else {
            format!("{:2.0}% load", cluster.load_pct)
        };
        let sep_str = if inner_width < 42 { "@" } else { " @ " };
        let freq_str = if inner_width < 42 {
            format!("{:4}MHz", cluster.cur_freq_mhz)
        } else {
            format!("{:4} MHz", cluster.cur_freq_mhz)
        };
        let range_str = if inner_width < 46 {
            format!(" [{}]", cluster.governor)
        } else if compact {
            format!(
                " [{}-{}, {}]",
                cluster.min_freq_mhz, cluster.max_freq_mhz, cluster.governor
            )
        } else {
            format!(
                " [{:4}-{:4} MHz, {}]",
                cluster.min_freq_mhz, cluster.max_freq_mhz, cluster.governor
            )
        };

        lines.push(Line::from(vec![
            Span::styled(label, Style::default().fg(col)),
            Span::styled(
                load_str,
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(sep_str),
            Span::styled(
                freq_str,
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(range_str, Style::default().fg(Color::DarkGray)),
        ]));
    }

    lines.push(Line::from(Span::styled(
        "─".repeat(inner_width.max(10)),
        Style::default().fg(Color::DarkGray),
    )));

    // Cores grouped by cluster:
    if !clusters.is_empty() {
        for cluster in clusters {
            let (prefix, col) = match cluster.name {
                name if name.contains("Gold") => ("Gold", Color::LightYellow),
                name if name.contains("Prime") => ("Prime", Color::LightRed),
                name if name.contains("Silver") => (
                    if inner_width < 45 { "Silv" } else { "Silver" },
                    Color::LightGreen,
                ),
                _ => ("Cluster", Color::Cyan),
            };
            let core_range =
                if let (Some(first), Some(last)) = (cluster.cores.first(), cluster.cores.last()) {
                    if first == last {
                        format!("C{}", first)
                    } else if inner_width < 45 {
                        format!("{}-{}", first, last)
                    } else {
                        format!("C{}-C{}", first, last)
                    }
                } else {
                    "C?".to_string()
                };
            let label = if inner_width < 45 {
                format!("{:<5}({:<3}): ", prefix, core_range)
            } else {
                format!("{:<6} ({:<5}): ", prefix, core_range)
            };
            let mut spans = vec![Span::styled(label, Style::default().fg(col))];
            for &core_idx in &cluster.cores {
                if let Some(cpu) = cpus.get(core_idx as usize) {
                    let u = cpu.cpu_usage();
                    let col = if u > 80.0 {
                        Color::Red
                    } else if u > 50.0 {
                        Color::Yellow
                    } else {
                        Color::Green
                    };
                    spans.push(Span::styled(
                        format!("C{}:{:2.0}% ", core_idx, u),
                        Style::default().fg(col),
                    ));
                }
            }
            lines.push(Line::from(spans));
        }
    } else {
        let mut spans = vec![Span::styled(
            "Cores         : ",
            Style::default().fg(Color::White),
        )];
        for (i, cpu) in cpus.iter().enumerate() {
            let u = cpu.cpu_usage();
            let col = if u > 80.0 {
                Color::Red
            } else if u > 50.0 {
                Color::Yellow
            } else {
                Color::Green
            };
            spans.push(Span::styled(
                format!("C{}:{:2.0}% ", i, u),
                Style::default().fg(col),
            ));
        }
        lines.push(Line::from(spans));
    }

    let cpu_block = Paragraph::new(lines).block(
        Block::default()
            .title(format!(" CPU Subsystem ({} Cores) ", cpus.len()))
            .borders(Borders::ALL)
            .style(Style::default().fg(Color::Cyan)),
    );
    frame.render_widget(cpu_block, area);
}

fn render_dual_brain_panel(
    frame: &mut Frame,
    area: Rect,
    gpu: &AdrenoGpuMetrics,
    hexagon: &HexagonNpuSnapshot,
    action_brain: &ActionBrainSnapshot,
) {
    let inner_width = area.width.saturating_sub(2);
    let mut lines = vec![
        npu_header_line(hexagon, inner_width),
        npu_geometry_line(hexagon, inner_width),
        npu_thermals_line(hexagon),
    ];
    lines.extend(npu_workload_lines(hexagon, inner_width));
    lines.push(gpu_line(gpu, inner_width));
    lines.push(Line::from(Span::styled(
        "─".repeat((inner_width as usize).max(10)),
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(action_brain_line(action_brain, inner_width));
    lines.push(action_brain_status_line(action_brain, inner_width));

    let brain_block = Paragraph::new(lines).block(
        Block::default()
            .title(" Dual-Brain Telemetry (AI + Action) ")
            .borders(Borders::ALL)
            .style(Style::default().fg(Color::Magenta)),
    );
    frame.render_widget(brain_block, area);
}

/// The NPU header: name, remoteproc state and the activity, live or latched from the first
/// engine that reports one, otherwise the snapshot's activity status.
fn npu_header_line(hexagon: &HexagonNpuSnapshot, inner_width: u16) -> Line<'_> {
    let state_color = if hexagon.is_available {
        Color::Green
    } else {
        Color::Red
    };

    // Detect live or latched speed across active processes for the header
    let mut header_activity: Option<(String, Color)> = None;
    for p in &hexagon.active_processes {
        let Some(ref em) = p.engine_metrics else {
            continue;
        };
        match engine_activity(em) {
            EngineActivity::Generating if em.decode_tokens_per_sec > 0.0 => {
                header_activity = Some((
                    format!("Active ({:.1} tok/s)", em.decode_tokens_per_sec),
                    Color::LightGreen,
                ));
                break;
            }
            EngineActivity::Prompt if em.prompt_tokens_per_sec > 0.0 => {
                header_activity = Some((
                    format!("Active (Prefill: {:.0} T/s)", em.prompt_tokens_per_sec),
                    Color::LightYellow,
                ));
                break;
            }
            EngineActivity::Idle => {
                if let (Some(tps), Some(age)) = (em.latched_decode_tps, em.seconds_since_active) {
                    if age < 5 && header_activity.is_none() {
                        header_activity =
                            Some((format!("Idle (last: {:.1} tok/s)", tps), Color::Cyan));
                    }
                }
            }
            _ => {}
        }
    }

    let (status_text, act_color) = if let Some((custom, col)) = header_activity {
        (custom, col)
    } else {
        let col = match hexagon.activity_status {
            s if s.contains("High") || s.contains("Prompt") => Color::LightRed,
            s if s.contains("Active") || s.contains("Token") => Color::LightGreen,
            s if s.contains("Light") => Color::LightCyan,
            _ => Color::DarkGray,
        };
        (hexagon.activity_status.to_string(), col)
    };

    Line::from(vec![
        Span::styled(
            if inner_width < 66 {
                "◆ AI BRAIN: "
            } else {
                "◆ THE AI BRAIN: "
            },
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if inner_width < 66 {
                format!("Hexagon {} ({} TOPS)", hexagon.core_id, hexagon.tops_rating)
            } else {
                format!(
                    "Qualcomm Hexagon {} ({} TOPS)",
                    hexagon.core_id, hexagon.tops_rating
                )
            },
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" | "),
        Span::styled(&hexagon.remoteproc_state, Style::default().fg(state_color)),
        Span::raw(" ["),
        Span::styled(
            status_text,
            Style::default().fg(act_color).add_modifier(Modifier::BOLD),
        ),
        Span::raw("]"),
    ])
}

/// NPU core silicon geometry: threads, HVX, HMX and VTCM.
fn npu_geometry_line(hexagon: &HexagonNpuSnapshot, inner_width: u16) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            if inner_width < 72 {
                "  Geometry: "
            } else {
                "  Core Geometry: "
            },
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled(
            if inner_width < 60 {
                format!("{}xThr", hexagon.hw_threads)
            } else {
                format!("{}x Threads", hexagon.hw_threads)
            },
            Style::default().fg(Color::Cyan),
        ),
        Span::styled(" | ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            if inner_width < 60 {
                format!("{}xHVX(1024b)", hexagon.hvx_units)
            } else {
                format!("{}x HVX (1024b)", hexagon.hvx_units)
            },
            Style::default()
                .fg(Color::LightMagenta)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" | ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            if inner_width < 60 {
                format!("{}xHMX", hexagon.hmx_units)
            } else if inner_width < 72 {
                format!("{}x HMX", hexagon.hmx_units)
            } else {
                format!("{}x HMX (Matrix)", hexagon.hmx_units)
            },
            Style::default()
                .fg(Color::LightYellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" | ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{}MB VTCM", hexagon.vtcm_sram_mb),
            Style::default().fg(Color::LightCyan),
        ),
    ])
}

/// NPU silicon zone temperatures, throttle level and GLINK interrupts.
fn npu_thermals_line(hexagon: &HexagonNpuSnapshot) -> Line<'static> {
    let fmt_temp = |val: Option<i32>| -> (String, Color) {
        match val {
            Some(t) => {
                let color = if t >= 80 {
                    Color::Red
                } else if t >= 65 {
                    Color::Yellow
                } else {
                    Color::Green
                };
                (format!("{}°C", t), color)
            }
            None => ("-".to_string(), Color::DarkGray),
        }
    };

    let (c_str, c_col) = fmt_temp(hexagon.silicon_thermals.core_vector_celsius);
    let (m_str, m_col) = fmt_temp(hexagon.silicon_thermals.matrix_hmx_celsius);
    let (v_str, v_col) = fmt_temp(hexagon.silicon_thermals.vtcm_sram_celsius);

    let (throttle_str, throttle_col) = match hexagon.throttle_level {
        Some(val) if val > 0 => (format!("{}/4", val), Color::Red),
        Some(val) => (format!("{}/4", val), Color::Green),
        None => ("-".to_string(), Color::DarkGray),
    };
    let irq_str = hexagon
        .glink_interrupts_per_sec
        .map(|i| format!(" | IRQs: {}/s", i))
        .unwrap_or_default();

    Line::from(vec![
        Span::styled("  Thermals: ", Style::default().fg(Color::DarkGray)),
        Span::styled("Core:", Style::default().fg(Color::DarkGray)),
        Span::styled(c_str, Style::default().fg(c_col)),
        Span::raw(" "),
        Span::styled("Mat:", Style::default().fg(Color::DarkGray)),
        Span::styled(m_str, Style::default().fg(m_col)),
        Span::raw(" "),
        Span::styled("VTCM:", Style::default().fg(Color::DarkGray)),
        Span::styled(v_str, Style::default().fg(v_col)),
        Span::styled(" | Throt: ", Style::default().fg(Color::DarkGray)),
        Span::styled(throttle_str, Style::default().fg(throttle_col)),
        Span::styled(irq_str, Style::default().fg(Color::Cyan)),
    ])
}

/// What an engine slot is doing, from its `slot_state` only. Each caller checks the speed or the
/// age it shows itself, because those checks differ between the header and the workload lines.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EngineActivity {
    Generating,
    Prompt,
    Idle,
    Other,
}

fn engine_activity(em: &LlamaEngineMetrics) -> EngineActivity {
    match em.slot_state.as_str() {
        "generating_tokens" => EngineActivity::Generating,
        "processing_prompt" => EngineActivity::Prompt,
        "idle" => EngineActivity::Idle,
        _ => EngineActivity::Other,
    }
}

/// The NPU workload lines: one process gets a title and an offload line, two or more get one
/// row each (at most two), and none gets the idle FastRPC and VRAM lines.
fn npu_workload_lines(hexagon: &HexagonNpuSnapshot, inner_width: u16) -> Vec<Line<'_>> {
    match hexagon.active_processes.as_slice() {
        [] => npu_idle_lines(hexagon),
        [p] => vec![workload_title_line(p), workload_offload_line(p, hexagon)],
        processes => processes
            .iter()
            .take(2)
            .enumerate()
            .map(|(idx, p)| workload_row(idx, p, inner_width))
            .collect(),
    }
}

/// The title line of the only NPU workload: model or process name, PID and port, polling CPU
/// and the engine speed.
fn workload_title_line(p: &FastRpcProcess) -> Line<'_> {
    let raw_name = p.model_name.as_deref().unwrap_or(&p.name);
    let model_title = raw_name.strip_suffix(".gguf").unwrap_or(raw_name);
    let port_str = p.port.map(|pt| format!(":{}", pt)).unwrap_or_default();

    let label = if p.model_name.is_some() {
        "  LLM Model: "
    } else {
        "  Workload: "
    };

    let mut title_spans = vec![
        Span::styled(label, Style::default().fg(Color::DarkGray)),
        Span::styled(
            model_title,
            Style::default()
                .fg(Color::LightGreen)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" [PID {}{}]", p.pid, port_str),
            Style::default().fg(Color::Yellow),
        ),
    ];
    if p.polling_cpu_pct > 5.0 {
        title_spans.push(Span::styled(
            format!(" (Poll CPU: {:.0}%)", p.polling_cpu_pct),
            Style::default()
                .fg(Color::LightRed)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if let Some(ref em) = p.engine_metrics {
        let activity = engine_activity(em);
        if activity == EngineActivity::Generating {
            title_spans.push(Span::styled(
                format!(" ⚡ {:.1} tok/s", em.decode_tokens_per_sec),
                Style::default()
                    .fg(Color::LightGreen)
                    .add_modifier(Modifier::BOLD),
            ));
        } else if activity == EngineActivity::Prompt {
            title_spans.push(Span::styled(
                format!(" ⚡ Prefill: {:.0} T/s", em.prompt_tokens_per_sec),
                Style::default()
                    .fg(Color::LightYellow)
                    .add_modifier(Modifier::BOLD),
            ));
        } else if let (Some(tps), Some(age)) = (em.latched_decode_tps, em.seconds_since_active) {
            let col = if age < 5 {
                Color::Cyan
            } else {
                Color::DarkGray
            };
            let s = if let Some(ptps) = em.latched_prompt_tps {
                format!(" [last: {:.1} T/s (P:{:.0})]", tps, ptps)
            } else {
                format!(" [last: {:.1} T/s]", tps)
            };
            title_spans.push(Span::styled(s, Style::default().fg(col)));
        } else {
            title_spans.push(Span::styled(
                " [idle]",
                Style::default().fg(Color::DarkGray),
            ));
        }
    }
    Line::from(title_spans)
}

/// The offload line of the only NPU workload: target device, llama.cpp options and the VRAM
/// allocation.
fn workload_offload_line(p: &FastRpcProcess, hexagon: &HexagonNpuSnapshot) -> Line<'static> {
    let vram_label = if hexagon.vram_is_estimated {
        "VRAM Alloc(est): "
    } else {
        "VRAM Alloc(DMA): "
    };
    let vram_val = hexagon
        .vram_allocated_mb
        .map(|m| format!("{}MB", m))
        .unwrap_or_else(|| "Dynamic".to_string());

    let mut offload_spans = vec![
        Span::styled("  Offload: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("dev:{}", p.target_device),
            Style::default().fg(Color::Cyan),
        ),
    ];
    if let Some(ngl) = p.n_gpu_layers {
        offload_spans.push(Span::styled(
            format!(" ngl:{}", ngl),
            Style::default().fg(Color::LightMagenta),
        ));
    }
    if let Some(thr) = p.n_threads {
        offload_spans.push(Span::styled(
            format!(" thr:{}", thr),
            Style::default().fg(Color::Yellow),
        ));
    }
    if p.flash_attn {
        offload_spans.push(Span::styled(" fa:on", Style::default().fg(Color::Green)));
    }
    if let Some(ctx) = p.context_size {
        offload_spans.push(Span::styled(
            format!(" ctx:{}", ctx),
            Style::default().fg(Color::DarkGray),
        ));
    }
    offload_spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
    offload_spans.push(Span::styled(
        vram_label,
        Style::default().fg(Color::DarkGray),
    ));
    offload_spans.push(Span::styled(
        vram_val,
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    ));
    Line::from(offload_spans)
}

/// One row per NPU workload when there are two or more: name (cut to fit the line), engine
/// speed, polling CPU, GPU layers and resident memory.
fn workload_row(idx: usize, p: &FastRpcProcess, inner_width: u16) -> Line<'static> {
    let raw_name = p.model_name.as_deref().unwrap_or(&p.name);
    let clean_name = raw_name.strip_suffix(".gguf").unwrap_or(raw_name);
    let port_str = p.port.map(|pt| format!(":{}", pt)).unwrap_or_default();
    let poll_str = if p.polling_cpu_pct > 5.0 {
        format!(" poll:{:.0}%", p.polling_cpu_pct)
    } else {
        String::new()
    };

    let tps_span = workload_row_speed(p, inner_width);
    let tps_len = tps_span.content.chars().count();

    let prefix = if inner_width < 55 {
        format!("  #{}{}: ", idx + 1, port_str)
    } else if p.model_name.is_some() {
        format!("  LLM #{}{}: ", idx + 1, port_str)
    } else {
        format!("  Proc #{}{}: ", idx + 1, port_str)
    };

    let vram_str = if inner_width < 55 {
        format!("[{:.1}G]", p.rss_mb as f32 / 1024.0)
    } else {
        format!("[{}MB]", p.rss_mb)
    };

    let ngl_str = if inner_width >= 75 {
        p.n_gpu_layers
            .map(|l| format!(" ngl:{}", l))
            .unwrap_or_default()
    } else {
        String::new()
    };

    // Compute budget for model name to prevent line wrap
    let overhead = prefix.chars().count()
        + 1
        + tps_len
        + 1
        + poll_str.chars().count()
        + ngl_str.chars().count()
        + 1
        + vram_str.chars().count();
    let max_model_len = (inner_width as usize).saturating_sub(overhead).max(8);
    let display_name = if clean_name.chars().count() > max_model_len {
        let mut s: String = clean_name
            .chars()
            .take(max_model_len.saturating_sub(1))
            .collect();
        s.push('…');
        s
    } else {
        clean_name.to_string()
    };

    let mut row_spans = vec![
        Span::styled(prefix, Style::default().fg(Color::DarkGray)),
        Span::styled(
            display_name,
            Style::default()
                .fg(Color::LightGreen)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        tps_span,
    ];
    if !poll_str.is_empty() {
        row_spans.push(Span::styled(poll_str, Style::default().fg(Color::LightRed)));
    }
    if !ngl_str.is_empty() {
        row_spans.push(Span::styled(
            ngl_str,
            Style::default().fg(Color::LightMagenta),
        ));
    }
    row_spans.push(Span::raw(" "));
    row_spans.push(Span::styled(vram_str, Style::default().fg(Color::Yellow)));
    Line::from(row_spans)
}

/// The engine speed of a workload row: live while generating or processing a prompt, the latched
/// speed after that, `[idle]` without engine metrics or a latched speed.
fn workload_row_speed(p: &FastRpcProcess, inner_width: u16) -> Span<'static> {
    let idle = || Span::styled("[idle]", Style::default().fg(Color::DarkGray));
    let Some(em) = p.engine_metrics.as_ref() else {
        return idle();
    };
    let activity = engine_activity(em);
    if activity == EngineActivity::Generating {
        let text = if inner_width < 55 {
            format!("⚡{:.1}T/s", em.decode_tokens_per_sec)
        } else {
            format!("⚡ {:.1} tok/s", em.decode_tokens_per_sec)
        };
        return Span::styled(
            text,
            Style::default()
                .fg(Color::LightGreen)
                .add_modifier(Modifier::BOLD),
        );
    }
    if activity == EngineActivity::Prompt {
        let text = if inner_width < 55 {
            format!("⚡P:{:.0}T/s", em.prompt_tokens_per_sec)
        } else {
            format!("⚡ Prefill: {:.0} T/s", em.prompt_tokens_per_sec)
        };
        return Span::styled(
            text,
            Style::default()
                .fg(Color::LightYellow)
                .add_modifier(Modifier::BOLD),
        );
    }
    let (Some(tps), Some(age)) = (em.latched_decode_tps, em.seconds_since_active) else {
        return idle();
    };
    let col = if age < 5 {
        Color::Cyan
    } else {
        Color::DarkGray
    };
    let text = if inner_width < 55 {
        format!("[{:.1}T/s]", tps)
    } else if inner_width >= 80 {
        if let Some(ptps) = em.latched_prompt_tps {
            format!("[last: {:.1} T/s (P:{:.0})]", tps, ptps)
        } else {
            format!("[last: {:.1} T/s]", tps)
        }
    } else {
        format!("[last: {:.1} T/s]", tps)
    };
    Span::styled(text, Style::default().fg(col))
}

/// The two lines shown when no process uses the NPU: FastRPC and VRAM availability.
fn npu_idle_lines(hexagon: &HexagonNpuSnapshot) -> Vec<Line<'static>> {
    let ready = hexagon.is_available && hexagon.remoteproc_state == "running";
    let fastrpc_label = if ready {
        Span::styled("/dev/fastrpc-cdsp ready", Style::default().fg(Color::Green))
    } else {
        Span::styled(
            "/dev/fastrpc-cdsp offline",
            Style::default().fg(Color::DarkGray),
        )
    };
    let vram_display = if ready {
        Span::styled(
            "Dynamic Zero-Copy Unified LPDDR5",
            Style::default().fg(Color::Cyan),
        )
    } else {
        Span::styled("Unavailable", Style::default().fg(Color::DarkGray))
    };
    vec![
        Line::from(vec![
            Span::styled("  Workloads: ", Style::default().fg(Color::DarkGray)),
            Span::styled("Idle", Style::default().fg(Color::DarkGray)),
            Span::styled(" | FastRPC: ", Style::default().fg(Color::DarkGray)),
            fastrpc_label,
        ]),
        Line::from(vec![
            Span::styled("  VRAM Allocation: ", Style::default().fg(Color::DarkGray)),
            vram_display,
        ]),
    ]
}

/// Adreno GPU: clock, busy share, VRAM and (from 70 columns) the governor.
fn gpu_line(gpu: &AdrenoGpuMetrics, inner_width: u16) -> Line<'static> {
    let gpu_freq_str = gpu
        .cur_freq_mhz
        .map(|f| format!("{} MHz", f))
        .unwrap_or_else(|| "N/A".to_string());
    let gpu_busy_str = gpu
        .duty_cycle_pct
        .map(|d| format!(" | Busy: {:.0}%", d))
        .unwrap_or_default();
    let gpu_vram_str = gpu
        .vram_used_mb
        .map(|v| format!(" | VRAM: {}MB", v))
        .unwrap_or_default();
    let gpu_gov_str = if inner_width >= 70 {
        gpu.governor
            .as_deref()
            .map(|g| format!(" [{}]", g))
            .unwrap_or_default()
    } else {
        String::new()
    };
    Line::from(vec![
        Span::styled("  Adreno 623 GPU: ", Style::default().fg(Color::DarkGray)),
        Span::styled(gpu_freq_str, Style::default().fg(Color::White)),
        Span::styled(gpu_busy_str, Style::default().fg(Color::Cyan)),
        Span::styled(gpu_vram_str, Style::default().fg(Color::LightYellow)),
        Span::styled(gpu_gov_str, Style::default().fg(Color::DarkGray)),
    ])
}

/// The Action Brain header: MCU and its serial link.
fn action_brain_line(action_brain: &ActionBrainSnapshot, inner_width: u16) -> Line<'_> {
    let link_color = if action_brain.is_available {
        Color::Green
    } else {
        Color::Red
    };
    let serial_display = if inner_width < 76 {
        action_brain
            .serial_device
            .strip_prefix("/dev/")
            .unwrap_or(&action_brain.serial_device)
    } else {
        &action_brain.serial_device
    };

    Line::from(vec![
        Span::styled(
            if inner_width < 76 {
                "◆ ACTION BRAIN: "
            } else {
                "◆ THE ACTION BRAIN: "
            },
            Style::default()
                .fg(Color::Blue)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if inner_width < 76 {
                "STM32H5 Cortex-M33 @250MHz"
            } else {
                "STM32H5F5 Cortex-M33 @ 250MHz"
            },
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" | "),
        Span::styled(serial_display, Style::default().fg(link_color)),
        Span::styled(
            if inner_width < 64 {
                String::new()
            } else {
                format!(" ({} baud)", action_brain.baudrate)
            },
            Style::default().fg(Color::DarkGray),
        ),
    ])
}

/// Action Brain RPC socket state and CAN buses.
fn action_brain_status_line(action_brain: &ActionBrainSnapshot, inner_width: u16) -> Line<'static> {
    let sock_color = if action_brain.router_socket_active {
        Color::Green
    } else {
        Color::DarkGray
    };
    let mut can_spans = vec![
        Span::styled(
            if inner_width < 60 {
                "  RPC sock: "
            } else {
                "  RPC router.sock: "
            },
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled(
            if action_brain.router_socket_active {
                "CONNECTED"
            } else {
                "INACTIVE"
            },
            Style::default().fg(sock_color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if inner_width < 66 {
                " | CAN: "
            } else {
                " | CAN Buses: "
            },
            Style::default().fg(Color::DarkGray),
        ),
    ];

    if !action_brain.can_interfaces.is_empty() {
        for can in &action_brain.can_interfaces {
            let color = if can.is_up {
                Color::Green
            } else {
                Color::DarkGray
            };
            can_spans.push(Span::styled(
                format!("{}:{} ", can.name, if can.is_up { "UP" } else { "DN" }),
                Style::default().fg(color),
            ));
        }
    } else {
        can_spans.push(Span::styled("None", Style::default().fg(Color::DarkGray)));
    }
    Line::from(can_spans)
}

#[allow(clippy::too_many_arguments)]
fn render_mid_grid(
    frame: &mut Frame,
    area: Rect,
    sys: &System,
    thermals: &VentunoThermals,
    power_fan: &HardwarePowerFan,
    mem_transfers: &MemoryTransferMetrics,
    storage: &StorageSnapshot,
    network: &NetworkSnapshot,
) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(50), // Memory, Transfers & Built-in Storage
            Constraint::Percentage(50), // Hardware Power, Thermals & Network
        ])
        .split(area);
    render_memory_panel(frame, cols[0], sys, mem_transfers, storage);
    render_power_panel(frame, cols[1], thermals, power_fan, network);
}

/// Left half of the mid grid: RAM, swap and ZRAM, memory transfers, the root disk and up to two
/// other drives.
fn render_memory_panel(
    frame: &mut Frame,
    area: Rect,
    sys: &System,
    mem_transfers: &MemoryTransferMetrics,
    storage: &StorageSnapshot,
) {
    let left_inner = area.width.saturating_sub(2) as usize;
    let mut mem_lines = memory_lines(sys, mem_transfers, left_inner);
    mem_lines.push(disk_usage_line(storage, left_inner));
    mem_lines.extend(extra_drives(storage).map(|d| drive_line(d, left_inner)));

    let mem_block = Paragraph::new(mem_lines).block(
        Block::default()
            .title(" Memory, Transfers & Built-in Storage ")
            .borders(Borders::ALL)
            .style(Style::default().fg(Color::Green)),
    );
    frame.render_widget(mem_block, area);
}

/// The RAM, available-and-swap and memory-transfer lines of the memory panel.
fn memory_lines(
    sys: &System,
    mem_transfers: &MemoryTransferMetrics,
    left_inner: usize,
) -> Vec<Line<'static>> {
    let total_ram_gb = sys.total_memory() as f64 / 1_073_741_824.0;
    let used_ram_gb = sys.used_memory() as f64 / 1_073_741_824.0;
    let avail_ram_gb = sys.available_memory() as f64 / 1_073_741_824.0;
    let ram_pct = (used_ram_gb / total_ram_gb.max(0.1)) * 100.0;

    let bar_width: usize = if left_inner < 52 { 10 } else { 16 };
    let filled = ((ram_pct / 100.0) * bar_width as f64).round() as usize;
    let empty = bar_width.saturating_sub(filled);
    let bar = format!("[{}{}]", "#".repeat(filled), "-".repeat(empty));

    let zram_str = get_zram_info()
        .map(|z| {
            format!(
                " | ZRAM:{:.0}/{:.0}MB",
                z.compr_data_size as f64 / 1_048_576.0,
                z.orig_data_size as f64 / 1_048_576.0
            )
        })
        .unwrap_or_default();

    let psi_mem_s = mem_transfers.psi_mem_some_avg10.unwrap_or(0.0);
    let psi_io_s = mem_transfers.psi_io_some_avg10.unwrap_or(0.0);
    let icc_str = mem_transfers
        .icc_mem_noc_peak_kbps
        .map(|bw| format!(" | ICC:{:.0}MB/s", bw as f64 / 1024.0))
        .unwrap_or_default();

    let mem_xfer_str = if left_inner < 54 {
        format!(
            "In:{:.0}K Out:{:.0}K Flt:{:.0}/s PSI:{:.1}/{:.1}%{}",
            mem_transfers.page_in_bytes_per_sec / 1024.0,
            mem_transfers.page_out_bytes_per_sec / 1024.0,
            mem_transfers.page_faults_per_sec,
            psi_mem_s,
            psi_io_s,
            icc_str
        )
    } else if left_inner < 60 {
        format!(
            "In:{:.0}K Out:{:.0}K/s | Flt:{:.0}/s | PSI:{:.1}/{:.1}%{}",
            mem_transfers.page_in_bytes_per_sec / 1024.0,
            mem_transfers.page_out_bytes_per_sec / 1024.0,
            mem_transfers.page_faults_per_sec,
            psi_mem_s,
            psi_io_s,
            icc_str
        )
    } else {
        format!(
            "In:{:.0}K/s Out:{:.0}K/s | Flt:{:.0}/s | PSI(M/I):{:.1}/{:.1}%{}",
            mem_transfers.page_in_bytes_per_sec / 1024.0,
            mem_transfers.page_out_bytes_per_sec / 1024.0,
            mem_transfers.page_faults_per_sec,
            psi_mem_s,
            psi_io_s,
            icc_str
        )
    };

    let ram_val_str = if left_inner < 52 {
        format!(
            "{:.2}/{:.2}GB ({:4.1}%) ",
            used_ram_gb, total_ram_gb, ram_pct
        )
    } else {
        format!(
            "{:.2} / {:.2} GB ({:4.1}%) ",
            used_ram_gb, total_ram_gb, ram_pct
        )
    };

    vec![
        Line::from(vec![
            Span::styled(
                "LPDDR5 RAM: ",
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(ram_val_str, Style::default().fg(Color::White)),
            Span::styled(bar, Style::default().fg(Color::Green)),
        ]),
        Line::from(vec![
            Span::styled("Available : ", Style::default().fg(Color::LightGreen)),
            Span::styled(
                format!("{:.2} GB", avail_ram_gb),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" | Swap: ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                if sys.total_swap() > 0 {
                    format!(
                        "{:.2}/{:.2}GB{}",
                        sys.used_swap() as f64 / 1_073_741_824.0,
                        sys.total_swap() as f64 / 1_073_741_824.0,
                        zram_str
                    )
                } else {
                    format!("None{}", zram_str)
                },
                Style::default().fg(Color::DarkGray),
            ),
        ]),
        Line::from(vec![
            Span::styled("Mem Xfer  : ", Style::default().fg(Color::LightCyan)),
            Span::styled(mem_xfer_str, Style::default().fg(Color::White)),
        ]),
    ]
}

/// The root disk line: the root drive's kind, used and total size of `/` (red from 90 %), then
/// read and write rates.
/// Below 54 columns the device name is left out; below 64 the units are short and the
/// utilization is left out.
fn disk_usage_line(storage: &StorageSnapshot, left_inner: usize) -> Line<'static> {
    let fs_pct = storage.root_used_pct;
    let fs_col = if fs_pct >= 90.0 {
        Color::LightRed
    } else {
        Color::White
    };
    let device = if left_inner < 54 {
        String::new()
    } else {
        format!("{} ", storage.primary_device)
    };
    let size_unit = if left_inner < 64 { "G" } else { "GB" };
    let usage = format!(
        "{}{:.1}/{:.1}{} ({:.0}%) ",
        device,
        storage.root_used_bytes as f64 / 1_073_741_824.0,
        storage.root_total_bytes as f64 / 1_073_741_824.0,
        size_unit,
        fs_pct
    );
    let read_mb = storage.read_bytes_per_sec / 1_048_576.0;
    let write_mb = storage.write_bytes_per_sec / 1_048_576.0;
    let rates = if left_inner < 64 {
        format!("| R:{:.1} W:{:.1}M/s", read_mb, write_mb)
    } else {
        format!(
            "| R:{:.1} W:{:.1}MB/s (Util:{:.0}%)",
            read_mb, write_mb, storage.util_pct
        )
    };
    let label = storage
        .drives
        .iter()
        .find(|d| d.device == storage.primary_device)
        .map_or(drive_kind_label(""), |d| drive_kind_label(&d.kind));
    Line::from(vec![
        Span::styled(label, Style::default().fg(Color::Cyan)),
        Span::styled(usage, Style::default().fg(fs_col)),
        Span::styled(rates, Style::default().fg(Color::DarkGray)),
    ])
}

/// Right half of the mid grid: board power and fan, thermals, Ethernet and WLAN.
fn render_power_panel(
    frame: &mut Frame,
    area: Rect,
    thermals: &VentunoThermals,
    power_fan: &HardwarePowerFan,
    network: &NetworkSnapshot,
) {
    let right_inner = area.width.saturating_sub(2) as usize;
    let eth_iface = network.interfaces.iter().find(|i| i.kind == "ethernet");
    let wlan_iface = network.interfaces.iter().find(|i| i.kind == "wlan");
    let power_lines = vec![
        power_fan_line(power_fan, right_inner),
        thermals_line(thermals, right_inner),
        ethernet_line(eth_iface, right_inner),
        wlan_line(wlan_iface, right_inner),
    ];

    let power_block = Paragraph::new(power_lines).block(
        Block::default()
            .title(" Power, Thermals & Network (ETH / Wi-Fi) ")
            .borders(Borders::ALL)
            .style(Style::default().fg(Color::Yellow)),
    );
    frame.render_widget(power_block, area);
}

fn power_fan_line(power_fan: &HardwarePowerFan, right_inner: usize) -> Line<'static> {
    let power_w_str = power_fan
        .board_power_watts
        .map(|w| {
            if right_inner < 60 {
                format!("{:.2}W", w)
            } else {
                format!("{:.2} W", w)
            }
        })
        .unwrap_or_else(|| "N/A".to_string());
    let volt_v_str = power_fan
        .board_voltage_v
        .map(|v| format!("{:.2}V", v))
        .unwrap_or_default();
    let curr_a_str = power_fan
        .board_current_a
        .map(|c| format!("/{:.2}A", c))
        .unwrap_or_default();
    let fan_rpm_str = power_fan
        .fan_rpm
        .map(|r| format!("{} RPM", r))
        .unwrap_or_else(|| "N/A".to_string());

    let rail_str = if right_inner < 60 {
        format!(" [{}{}]", volt_v_str, curr_a_str)
    } else {
        format!(
            " [{}{} @ {}]",
            volt_v_str,
            curr_a_str,
            power_fan.power_device.as_deref().unwrap_or("INA232")
        )
    };

    Line::from(vec![
        Span::styled(
            if right_inner < 54 {
                "Power : "
            } else if right_inner < 60 {
                "Power   : "
            } else {
                "Board Power: "
            },
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            power_w_str,
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(rail_str, Style::default().fg(Color::DarkGray)),
        Span::styled(
            " | Fan: ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            fan_rpm_str,
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
    ])
}

/// Thermals: CPU Gold, CPU Silver, GPU, NPU, RAM, PMIC/Board.
fn thermals_line(thermals: &VentunoThermals, right_inner: usize) -> Line<'static> {
    let deg_suffix = if right_inner < 64 { "°" } else { "°C" };
    let temp = |t: Option<i32>| {
        t.map(|t| format!("{}{}", t, deg_suffix))
            .unwrap_or_else(|| "-".to_string())
    };
    let t_gold = temp(thermals.cpu_gold_celsius);
    let t_silver = temp(thermals.cpu_silver_celsius);
    let t_gpu = temp(thermals.gpu_celsius);
    let t_npu = temp(thermals.npu_nsp_celsius);
    let t_ram = temp(thermals.ram_celsius);
    let t_pmic = temp(thermals.pmic_board_celsius);

    Line::from(vec![
        Span::styled(
            if right_inner < 54 {
                "Therm : "
            } else {
                "Thermals: "
            },
            Style::default().fg(Color::LightRed),
        ),
        Span::styled(
            if right_inner < 56 {
                format!("G:{} ", t_gold)
            } else {
                format!("Gold:{} ", t_gold)
            },
            Style::default().fg(Color::White),
        ),
        Span::styled(
            if right_inner < 56 {
                format!("S:{} ", t_silver)
            } else {
                format!("Silv:{} ", t_silver)
            },
            Style::default().fg(Color::White),
        ),
        Span::styled(format!("GPU:{} ", t_gpu), Style::default().fg(Color::White)),
        Span::styled(
            format!("NPU:{} ", t_npu),
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if right_inner < 54 {
                format!("R:{} ", t_ram)
            } else {
                format!("RAM:{} ", t_ram)
            },
            Style::default().fg(Color::White),
        ),
        Span::styled(
            if right_inner < 54 {
                format!("PM:{}", t_pmic)
            } else {
                format!("PMIC:{}", t_pmic)
            },
            Style::default().fg(Color::Cyan),
        ),
    ])
}

fn ethernet_line(eth: Option<&NetInterfaceMetrics>, right_inner: usize) -> Line<'static> {
    let Some(eth) = eth else {
        return Line::from(vec![
            Span::styled("Ethernet: ", Style::default().fg(Color::LightBlue)),
            Span::styled("None", Style::default().fg(Color::DarkGray)),
        ]);
    };
    let spd = eth
        .speed_mbps
        .map(|s| {
            if right_inner < 54 {
                if s == 2500 {
                    " 2.5G".to_string()
                } else if s >= 1000 && s % 1000 == 0 {
                    format!(" {}G", s / 1000)
                } else {
                    format!(" {}M", s)
                }
            } else {
                format!(" {}Mbps", s)
            }
        })
        .unwrap_or_default();
    let rate_str = if right_inner < 54 {
        format!(
            "| RX:{:.2} TX:{:.2}M/s",
            eth.rx_bytes_per_sec / 1_048_576.0,
            eth.tx_bytes_per_sec / 1_048_576.0
        )
    } else if right_inner < 62 {
        format!(
            "| RX:{:.2} TX:{:.2}MB/s",
            eth.rx_bytes_per_sec / 1_048_576.0,
            eth.tx_bytes_per_sec / 1_048_576.0
        )
    } else {
        format!(
            "| RX:{:.2}MB/s TX:{:.2}MB/s",
            eth.rx_bytes_per_sec / 1_048_576.0,
            eth.tx_bytes_per_sec / 1_048_576.0
        )
    };
    Line::from(vec![
        Span::styled(
            if right_inner < 54 {
                "ETH   : "
            } else {
                "Ethernet: "
            },
            Style::default().fg(Color::LightBlue),
        ),
        Span::styled(
            format!(
                "{} ({}{}) ",
                eth.name,
                if eth.is_up { "up" } else { "down" },
                spd
            ),
            Style::default().fg(Color::White),
        ),
        Span::styled(rate_str, Style::default().fg(Color::Cyan)),
    ])
}

fn wlan_line(wlan: Option<&NetInterfaceMetrics>, right_inner: usize) -> Line<'static> {
    let Some(wlan) = wlan else {
        return Line::from(vec![
            Span::styled("WLAN    : ", Style::default().fg(Color::LightGreen)),
            Span::styled("None", Style::default().fg(Color::DarkGray)),
        ]);
    };
    let sig = wlan
        .signal_dbm
        .map(|d| format!("{}dBm", d))
        .unwrap_or_default();
    let qual = wlan
        .link_quality
        .map(|q| {
            if right_inner < 54 {
                format!(" Q{}", q)
            } else if right_inner < 62 {
                format!(" {}/70", q)
            } else {
                format!(" Q:{}/70", q)
            }
        })
        .unwrap_or_default();
    let status_inner = if !wlan.is_up {
        "down".to_string()
    } else if right_inner < 62 && !sig.is_empty() {
        format!("{}{}", sig, qual)
    } else if sig.is_empty() {
        format!("up{}", qual)
    } else {
        format!("up {}{}", sig, qual)
    };
    let rate_str = if right_inner < 62 {
        format!(
            "| RX:{:.2} TX:{:.2}M/s",
            wlan.rx_bytes_per_sec / 1_048_576.0,
            wlan.tx_bytes_per_sec / 1_048_576.0
        )
    } else {
        format!(
            "| RX:{:.2}MB/s TX:{:.2}MB/s",
            wlan.rx_bytes_per_sec / 1_048_576.0,
            wlan.tx_bytes_per_sec / 1_048_576.0
        )
    };
    Line::from(vec![
        Span::styled(
            if right_inner < 54 {
                "WLAN  : "
            } else {
                "WLAN    : "
            },
            Style::default().fg(Color::LightGreen),
        ),
        Span::styled(
            format!("{} ({}) ", wlan.name, status_inner),
            Style::default().fg(Color::White),
        ),
        Span::styled(rate_str, Style::default().fg(Color::Cyan)),
    ])
}

fn render_process_table(
    frame: &mut Frame,
    area: Rect,
    processes: &[ProcessInfo],
    ui_state: &UiState,
) {
    let header_cells = [
        "PID", "Name", "User", "CPU %", "Mem %", "Nice", "Core", "Th", "State",
    ]
    .iter()
    .map(|h| {
        Span::styled(
            *h,
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )
    });
    let header = Row::new(header_cells).height(1).bottom_margin(0);

    let matching_count = ui_state.visible(processes).count();

    let rows: Vec<Row> = ui_state
        .visible(processes)
        .skip(ui_state.scroll_offset)
        .map(|p| {
            let is_ai = p.name.contains("llama")
                || p.name.contains("qnn")
                || p.name.contains("fastrpc")
                || p.name.contains("arduino");
            let name_style = if is_ai {
                Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::White)
            };

            let cluster_label = crate::hardware::get_core_cluster_label(p.cpu_core);
            let core_label = format!("{} ({})", p.cpu_core, cluster_label);

            Row::new(vec![
                Span::raw(p.pid.to_string()),
                Span::styled(&p.name, name_style),
                Span::raw(&p.user),
                Span::styled(
                    format!("{:5.1}", p.cpu),
                    if p.cpu > 50.0 {
                        Style::default().fg(Color::Red)
                    } else {
                        Style::default()
                    },
                ),
                Span::raw(format!("{:5.1}", p.mem)),
                Span::raw(p.nice.to_string()),
                Span::styled(
                    core_label,
                    if crate::hardware::is_big_core(p.cpu_core) {
                        Style::default().fg(Color::Yellow)
                    } else {
                        Style::default().fg(Color::DarkGray)
                    },
                ),
                Span::raw(p.num_threads.to_string()),
                Span::raw(p.state.to_string()),
            ])
        })
        .collect();

    let title = format_process_table_title(ui_state, matching_count);

    let table = Table::new(
        rows,
        [
            Constraint::Length(8),
            Constraint::Length(24),
            Constraint::Length(12),
            Constraint::Length(8),
            Constraint::Length(8),
            Constraint::Length(6),
            Constraint::Length(12),
            Constraint::Length(5),
            Constraint::Length(6),
        ],
    )
    .header(header)
    .block(
        Block::default()
            .title(title)
            .borders(Borders::ALL)
            .style(Style::default().fg(Color::DarkGray)),
    );

    frame.render_widget(table, area);
}

pub fn format_process_table_title(ui_state: &UiState, total_matching: usize) -> String {
    if ui_state.filter_mode {
        format!(" Process List [Filter: {}_] ", ui_state.process_filter)
    } else if !ui_state.process_filter.is_empty() && ui_state.scroll_offset > 0 {
        format!(
            " Process List [Filter: {}] [Offset: +{}/{}] ",
            ui_state.process_filter, ui_state.scroll_offset, total_matching
        )
    } else if !ui_state.process_filter.is_empty() {
        format!(" Process List [Filter: {}] ", ui_state.process_filter)
    } else if ui_state.scroll_offset > 0 {
        format!(
            " Process List [Offset: +{}/{}] ",
            ui_state.scroll_offset, total_matching
        )
    } else {
        " Process List ".to_string()
    }
}

fn render_footer(frame: &mut Frame, area: Rect) {
    let footer_text = Line::from(vec![
        Span::styled(
            " Q / Esc",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" Quit | "),
        Span::styled(
            "▲/▼ or j/k",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" Scroll | "),
        Span::styled(
            "c/m/p/n",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" Sort | "),
        Span::styled(
            "/",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" Filter | "),
        Span::styled(
            "Big: 0-3 (A78C) | Little: 4-7 (A55)",
            Style::default().fg(Color::Yellow),
        ),
    ]);

    let footer = Paragraph::new(footer_text);
    frame.render_widget(footer, area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_cache::EnvGuard;
    use crate::test_support::{
        assert_golden, fixture_action_brain, fixture_gpu, fixture_hexagon, fixture_network,
        fixture_power_fan, fixture_storage, fixture_sysfs_root, fixture_thermals,
        fixture_transfers, render_to_text, EngineFixture,
    };

    /// Panel widths whose inner width (width - 2) is the last width below and the first width at
    /// each of the dual-brain panel's width thresholds (55, 60, 64, 66, 70, 72, 75, 76 and 80), so
    /// an off-by-one change to a threshold shows in the goldens, and one wide panel (120) where no
    /// line is cut off.
    const DUAL_BRAIN_WIDTHS: [u16; 18] = [
        56, 57, 61, 62, 65, 66, 67, 68, 71, 72, 73, 74, 76, 77, 78, 81, 82, 120,
    ];
    /// 9 content rows today, 2 border rows and 1 spare row, so a new line shows in the goldens.
    const DUAL_BRAIN_HEIGHT: u16 = 12;

    /// The dual-brain panel for one engine state, rendered at every width in
    /// [`DUAL_BRAIN_WIDTHS`]. The panel reads only its arguments.
    fn dual_brain_text(engine: EngineFixture) -> String {
        let (gpu, hexagon, action_brain) = (
            fixture_gpu(),
            fixture_hexagon(engine),
            fixture_action_brain(),
        );
        let mut out = String::new();
        for width in DUAL_BRAIN_WIDTHS {
            out.push_str(&format!("=== width {width} (inner {}) ===\n", width - 2));
            out.push_str(&render_to_text(width, DUAL_BRAIN_HEIGHT, |f| {
                render_dual_brain_panel(f, f.area(), &gpu, &hexagon, &action_brain)
            }));
        }
        out
    }

    #[test]
    fn test_dual_brain_panel_generating() {
        assert_golden(
            "dual_brain_generating",
            &dual_brain_text(EngineFixture::Generating),
        );
    }

    #[test]
    fn test_dual_brain_panel_prompt() {
        assert_golden("dual_brain_prompt", &dual_brain_text(EngineFixture::Prompt));
    }

    #[test]
    fn test_dual_brain_panel_idle_latched() {
        assert_golden(
            "dual_brain_idle_latched",
            &dual_brain_text(EngineFixture::IdleLatched),
        );
    }

    #[test]
    fn test_dual_brain_panel_no_process() {
        assert_golden(
            "dual_brain_no_process",
            &dual_brain_text(EngineFixture::NoProcess),
        );
    }

    /// Inner widths (width / 2 - 2 for each half) on each side of the mid-grid thresholds: 52, 54,
    /// 60 and 64 on the left (memory and storage), 54, 56, 60, 62 and 64 on the right (power,
    /// thermals and network). The last one is a wide grid where no line is cut off.
    const MID_GRID_INNER_WIDTHS: [u16; 13] = [51, 52, 53, 54, 55, 56, 59, 60, 61, 62, 63, 64, 90];
    /// 5 content rows today, 2 border rows and 1 spare row.
    const MID_GRID_HEIGHT: u16 = 8;

    /// The mid grid at every width in [`MID_GRID_INNER_WIDTHS`]. RAM and swap come from
    /// `System::new()`, which reads nothing and reports 0 (sysinfo has no setters); ZRAM comes
    /// from the fake sysfs root.
    fn mid_grid_text(storage: &StorageSnapshot) -> String {
        let root = fixture_sysfs_root();
        let _guard = EnvGuard::set_root(root.path());
        let sys = System::new();
        let (thermals, power_fan, transfers, network) = (
            fixture_thermals(),
            fixture_power_fan(),
            fixture_transfers(),
            fixture_network(),
        );
        let mut out = String::new();
        for inner in MID_GRID_INNER_WIDTHS {
            let width = 2 * (inner + 2);
            out.push_str(&format!("=== width {width} (inner {inner} per half) ===\n"));
            out.push_str(&render_to_text(width, MID_GRID_HEIGHT, |f| {
                render_mid_grid(
                    f,
                    f.area(),
                    &sys,
                    &thermals,
                    &power_fan,
                    &transfers,
                    storage,
                    &network,
                )
            }));
        }
        out
    }

    /// eMMC root drive and an NVMe drive at `/data`.
    #[test]
    fn test_mid_grid_emmc_root_and_nvme_data() {
        assert_golden("mid_grid_emmc_nvme", &mid_grid_text(&fixture_storage()));
    }

    /// The root filesystem on the NVMe drive; the eMMC drive is not mounted.
    #[test]
    fn test_mid_grid_nvme_root() {
        const GIB: u64 = 1 << 30;
        let mut storage = fixture_storage();
        storage.primary_device = "nvme0n1".to_string();
        storage.device_capacity_bytes = 465 * GIB;
        storage.root_total_bytes = 458 * GIB;
        storage.root_used_bytes = 37 * GIB;
        storage.root_available_bytes = 421 * GIB;
        storage.root_used_pct = 8.1;
        storage.read_bytes_per_sec = 1_048_576.0;
        storage.write_bytes_per_sec = 0.0;
        storage.util_pct = 3.0;
        for d in &mut storage.drives {
            if d.kind == "nvme" {
                d.mounts[0].mount_point = "/".to_string();
            } else {
                d.mounts.clear();
            }
        }
        assert_golden("mid_grid_nvme_root", &mid_grid_text(&storage));
    }

    #[test]
    fn test_root_disk_label_follows_the_root_drive_kind() {
        let label =
            |storage: &StorageSnapshot| disk_usage_line(storage, 90).spans[0].content.to_string();
        let mut storage = fixture_storage();
        assert_eq!(label(&storage), "eMMC Disk : ");
        storage.primary_device = "nvme0n1".to_string();
        assert_eq!(label(&storage), "NVMe Disk : ");
        storage.drives[1].kind = "mystery".to_string();
        assert_eq!(label(&storage), "Disk      : ");
        storage.drives.clear();
        assert_eq!(label(&storage), "Disk      : ");
    }

    #[test]
    fn test_dual_brain_panel_two_processes() {
        assert_golden("dual_brain_two", &dual_brain_text(EngineFixture::Two));
    }

    #[test]
    fn test_ui_state_defaults() {
        let state = UiState::default();
        assert_eq!(state.process_sort, ProcessSortMode::CpuDesc);
        assert!(state.process_filter.is_empty());
        assert!(!state.filter_mode);
        assert_eq!(state.scroll_offset, 0);
    }

    #[test]
    fn test_format_process_table_title() {
        let mut state = UiState::default();
        assert_eq!(format_process_table_title(&state, 20), " Process List ");

        state.scroll_offset = 5;
        assert_eq!(
            format_process_table_title(&state, 20),
            " Process List [Offset: +5/20] "
        );

        state.process_filter = "llama".to_string();
        assert_eq!(
            format_process_table_title(&state, 2),
            " Process List [Filter: llama] [Offset: +5/2] "
        );

        state.scroll_offset = 0;
        assert_eq!(
            format_process_table_title(&state, 2),
            " Process List [Filter: llama] "
        );

        state.filter_mode = true;
        assert_eq!(
            format_process_table_title(&state, 2),
            " Process List [Filter: llama_] "
        );
    }

    fn process(pid: u32, name: &str, cpu: f32, cpu_core: u32) -> ProcessInfo {
        ProcessInfo {
            pid,
            name: name.to_string(),
            user: "root".to_string(),
            cpu,
            mem: 1.5,
            nice: 0,
            cpu_core,
            state: 'S',
            num_threads: 4,
        }
    }

    /// The process table under each filter state: no filter, a filter in another case, no
    /// match, a non-ASCII filter in another case, a filter with a scroll offset, and filter
    /// typing mode. Core labels come from the fake sysfs root.
    #[test]
    fn test_process_table_filter() {
        let root = fixture_sysfs_root();
        let _guard = EnvGuard::set_root(root.path());
        let processes = [
            process(2412, "llama-server", 62.5, 6),
            process(2577, "Llama-Bench", 12.0, 4),
            process(3101, "Łódź-worker", 3.0, 1),
            process(118, "kworker/u16:2", 0.5, 0),
            process(1, "systemd", 0.1, 2),
        ];
        let cases: [(&str, usize, bool); 6] = [
            ("", 0, false),
            ("LLAMA", 0, false),
            ("zzz", 0, false),
            ("ŁÓDŹ", 0, false),
            ("llama", 1, false),
            ("ll", 0, true),
        ];
        let mut out = String::new();
        for (filter, scroll_offset, filter_mode) in cases {
            let ui_state = UiState {
                process_filter: filter.to_string(),
                scroll_offset,
                filter_mode,
                ..UiState::default()
            };
            out.push_str(&format!(
                "=== filter {filter:?} offset {scroll_offset} typing {filter_mode} ===\n"
            ));
            out.push_str(&render_to_text(100, 9, |f| {
                render_process_table(f, f.area(), &processes, &ui_state)
            }));
        }
        assert_golden("process_table_filter", &out);
    }

    #[test]
    fn test_ui_state_visible_filters_by_name_without_case() {
        let processes = [
            process(2412, "llama-server", 62.5, 6),
            process(2577, "Llama-Bench", 12.0, 4),
            process(3101, "Łódź-worker", 3.0, 1),
            process(1, "systemd", 0.1, 2),
        ];
        let pids = |filter: &str| -> Vec<u32> {
            let ui_state = UiState {
                process_filter: filter.to_string(),
                ..UiState::default()
            };
            ui_state.visible(&processes).map(|p| p.pid).collect()
        };
        assert_eq!(pids(""), [2412, 2577, 3101, 1]);
        assert_eq!(pids("llama"), [2412, 2577]);
        assert_eq!(pids("LLAMA"), [2412, 2577]);
        assert_eq!(pids("ŁÓDŹ"), [3101]);
        assert_eq!(pids("zzz"), [] as [u32; 0]);
    }

    fn line_text(line: &Line) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    fn nvme(width: u8) -> DriveSnapshot {
        use crate::hardware::{DriveMount, PcieLink};
        DriveSnapshot {
            device: "nvme0n1".to_string(),
            kind: "nvme".to_string(),
            capacity_bytes: 500_107_862_016,
            mounts: vec![DriveMount {
                mount_point: "/data".to_string(),
                partition: "nvme0n1p1".to_string(),
                fs_type: "ext4".to_string(),
                total_bytes: 491_106_508_800,
                used_bytes: 57_344,
                available_bytes: 491_089_674_240,
                used_pct: 0.0,
            }],
            write_bytes_per_sec: 1_572_864_000.0,
            util_pct: 97.0,
            temp_c: Some(41.9),
            temp_max_c: Some(89.85),
            pcie_link: Some(PcieLink {
                speed: "16.0 GT/s".to_string(),
                width,
                max_speed: "16.0 GT/s".to_string(),
                max_width: 4,
                degraded: width < 4,
            }),
            ..DriveSnapshot::default()
        }
    }

    #[test]
    fn test_drive_line_nvme_widths() {
        assert_eq!(
            line_text(&drive_line(&nvme(4), 70)),
            "NVMe Disk : /data 0.0/457.4GB (0%) 42C | R:0.0 W:1500.0MB/s (Util:97%)"
        );
        assert_eq!(
            line_text(&drive_line(&nvme(1), 58)),
            "NVMe Disk : /data 0.0/457.4G (0%) 42C x1/4 | R:0.0 W:1500.0M/s"
        );
        assert_eq!(
            line_text(&drive_line(&nvme(1), 51)),
            "NVMe Disk : /data 0%/457G 42C x1/4 | R:0 W:1500M/s"
        );
        assert!(line_text(&drive_line(&nvme(1), 51)).chars().count() <= 51);
        let mut unmounted = nvme(4);
        unmounted.mounts.clear();
        assert!(line_text(&drive_line(&unmounted, 50))
            .starts_with("NVMe Disk : nvme0n1 466G not mounted"));
    }

    #[test]
    fn test_extra_drives_skip_primary_and_cap_at_two() {
        let mut storage = StorageSnapshot {
            primary_device: "mmcblk0".to_string(),
            ..StorageSnapshot::default()
        };
        let mut emmc = nvme(4);
        emmc.device = "mmcblk0".to_string();
        storage.drives = vec![emmc, nvme(4), nvme(4), nvme(4)];
        assert_eq!(extra_drives(&storage).count(), 2);
        assert!(extra_drives(&storage).all(|d| d.device != "mmcblk0"));
    }
}
