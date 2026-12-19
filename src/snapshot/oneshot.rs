// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

//! Plain-text one-shot report (`--oneshot`).

use std::fmt::Write as _;

use super::types::{CpuSnapshot, HostInfo, MemorySnapshot, StatsSnapshot, VentopSnapshot};
use crate::action_brain::ActionBrainSnapshot;
use crate::diagnostics::AiDiagnostics;
use crate::hardware::{
    get_core_cluster_label, AdrenoGpuMetrics, DriveSnapshot, HardwarePowerFan, NetworkSnapshot,
    StorageSnapshot, VentunoThermals,
};
use crate::hexagon::{FastRpcProcess, HexagonNpuSnapshot};
use crate::sysinfo_ext::ProcessAffinityProfile;

const RULE: &str =
    "================================================================================";

/// Format a snapshot as the human-readable `--oneshot` report.
pub fn format_oneshot(s: &VentopSnapshot) -> String {
    let mut out = String::new();
    write_header(&mut out, &s.host, &s.stats);
    write_cpu(&mut out, &s.cpu);
    write_ai_brain(&mut out, &s.hexagon_npu);
    write_action_brain(&mut out, &s.action_brain);
    write_gpu(&mut out, &s.gpu);
    write_power_fan(&mut out, &s.power_fan);
    write_thermals(&mut out, &s.thermals);
    write_memory(&mut out, &s.memory);
    write_storage(&mut out, &s.storage);
    write_network(&mut out, &s.network);
    write_diagnostics(&mut out, &s.ai_diagnostics);
    if let Some(ref procs) = s.tracked_processes {
        write_tracked_processes(&mut out, procs);
    }
    let _ = writeln!(out, "{RULE}");
    out
}

/// `value` formatted by `f`, or `none` when it is absent.
fn opt_or<T>(value: Option<T>, none: &str, f: impl FnOnce(T) -> String) -> String {
    value.map(f).unwrap_or_else(|| none.to_string())
}

/// A blank line, then `--- title ---`.
fn write_section_title(out: &mut String, title: &str) {
    let _ = writeln!(out);
    let _ = writeln!(out, "--- {title} ---");
}

fn write_header(out: &mut String, host: &HostInfo, stats: &StatsSnapshot) {
    let _ = writeln!(out, "{RULE}");
    let _ = writeln!(
        out,
        "  VENTOP-AI TELEMETRY SNAPSHOT - {} ({})",
        host.board, host.soc
    );
    let _ = writeln!(out, "{RULE}");
    let _ = writeln!(
        out,
        "Kernel: {} | Arch: {} | Uptime: {}s",
        host.kernel, host.architecture, stats.uptime_secs
    );
    let _ = writeln!(
        out,
        "Load Avg: {:.2}, {:.2}, {:.2}",
        stats.load_avg_1m, stats.load_avg_5m, stats.load_avg_15m
    );
}

fn write_cpu(out: &mut String, cpu: &CpuSnapshot) {
    write_section_title(out, "CPU CLUSTERS (8 Cores)");
    for cluster in &cpu.clusters {
        let _ = writeln!(
            out,
            "  {}: {} MHz [governor: {}]",
            cluster.name, cluster.cur_freq_mhz, cluster.governor
        );
    }
    let _ = writeln!(
        out,
        "  Total CPU Load: {:.1}% (User: {:.1}%, Sys: {:.1}%, IOWait: {:.1}%, Idle: {:.1}%)",
        cpu.total_load_pct, cpu.user_pct, cpu.system_pct, cpu.iowait_pct, cpu.idle_pct
    );
}

fn write_ai_brain(out: &mut String, npu: &HexagonNpuSnapshot) {
    write_section_title(out, "THE AI BRAIN: Qualcomm Hexagon NPU (40 TOPS)");
    let _ = writeln!(
        out,
        "  Core: {} ({}) | Activity: {} | GLINK IRQs: {}/s",
        npu.core_id,
        npu.arch_version,
        npu.activity_status,
        npu.glink_interrupts_per_sec.unwrap_or(0)
    );
    let _ = writeln!(
        out,
        "  Silicon Units: {}x HW Threads | {}x HVX (1024-bit) | {}x HMX Matrix | {} MB VTCM",
        npu.hw_threads, npu.hvx_units, npu.hmx_units, npu.vtcm_sram_mb
    );
    let therm = &npu.silicon_thermals;
    let celsius = |t: Option<i32>| opt_or(t, "-", |t| format!("{}°C", t));
    let _ = writeln!(
        out,
        "  Silicon Thermals: Core/HVX: {} | Matrix: {} | VTCM: {} (Peak: {})",
        celsius(therm.core_vector_celsius),
        celsius(therm.matrix_hmx_celsius),
        celsius(therm.vtcm_sram_celsius),
        celsius(therm.peak_celsius)
    );
    let vram_type = if npu.vram_is_estimated {
        "RSS estimated"
    } else {
        "DMA-BUF"
    };
    let vram_str = npu
        .vram_allocated_mb
        .map(|m| format!("{} MB", m))
        .unwrap_or_else(|| {
            if npu.is_available {
                "Dynamic".to_string()
            } else {
                "N/A".to_string()
            }
        });
    let throttle_str = opt_or(npu.throttle_level, "N/A", |t| format!("{}/4", t));
    let _ = writeln!(
        out,
        "  Status: {} | VRAM Allocated ({}): {} | Throttle Level: {}",
        npu.remoteproc_state, vram_type, vram_str, throttle_str
    );
    if npu.power_above_idle_w > 0.0 {
        let _ = writeln!(
            out,
            "  Inference Power: +{:.1} W above idle (baseline: {:.1} W)",
            npu.power_above_idle_w, npu.power_idle_baseline_w
        );
    }
    if npu.polling_cpu_pct > 0.0 {
        let _ = writeln!(out, "  Polling Host CPU: {:.1}%", npu.polling_cpu_pct);
    }
    if npu.active_processes.is_empty() {
        let _ = writeln!(out, "  Active FastRPC Workloads: None");
        return;
    }
    let _ = writeln!(out, "  Active FastRPC Workloads:");
    for p in &npu.active_processes {
        write_fastrpc_process(out, p);
    }
}

fn write_fastrpc_process(out: &mut String, p: &FastRpcProcess) {
    let _ = writeln!(
        out,
        "    - PID {}: {} [RSS: {} MB] (Model: {})",
        p.pid,
        p.name,
        p.rss_mb,
        p.model_name.as_deref().unwrap_or("Unknown")
    );
    let poll_str = if p.polling_cpu_pct > 0.0 {
        format!(" | poll_cpu={:.1}%", p.polling_cpu_pct)
    } else {
        String::new()
    };
    let _ = writeln!(
        out,
        "      Offload: dev={} | layers={} | threads={} | flash_attn={} | ctx={} | port={}{}",
        p.device,
        opt_or(p.n_gpu_layers, "-", |v| v.to_string()),
        opt_or(p.n_threads, "-", |v| v.to_string()),
        p.flash_attn,
        opt_or(p.context_size, "-", |v| v.to_string()),
        opt_or(p.port, "-", |v| v.to_string()),
        poll_str
    );
    if let Some(ref em) = p.engine_metrics {
        let _ = writeln!(
            out,
            "      Engine Metrics: prompt={:.1} TPS | decode={:.1} TPS | cached_tokens={} | slot_state={}",
            em.prompt_tokens_per_sec,
            em.decode_tokens_per_sec,
            em.prompt_tokens_cached,
            em.slot_state
        );
    }
    if p.devices.len() > 1 {
        let _ = writeln!(out, "      Open FastRPC Nodes: {}", p.devices.join(", "));
    }
}

fn write_action_brain(out: &mut String, ab: &ActionBrainSnapshot) {
    write_section_title(out, "THE ACTION BRAIN: STM32H5 Real-Time Coprocessor");
    let _ = writeln!(out, "  MCU: {} | RTOS: {}", ab.mcu_model, ab.rtos);
    let _ = writeln!(
        out,
        "  Serial Link: {} ({} baud) | router.sock: {}",
        ab.serial_device,
        ab.baudrate,
        if ab.router_socket_active {
            "ACTIVE"
        } else {
            "INACTIVE"
        }
    );
    if !ab.can_interfaces.is_empty() {
        let _ = write!(out, "  CAN Interfaces: ");
        for can in &ab.can_interfaces {
            let _ = write!(
                out,
                "{}: {}  ",
                can.name,
                if can.is_up { "UP" } else { "DOWN" }
            );
        }
        let _ = writeln!(out);
    }
}

fn write_gpu(out: &mut String, gpu: &AdrenoGpuMetrics) {
    write_section_title(out, "ADRENO 623 GPU");
    let _ = writeln!(
        out,
        "  Clock: {} | Governor: {} | Busy: {} | VRAM: {}",
        opt_or(gpu.cur_freq_mhz, "N/A", |f| format!("{} MHz", f)),
        gpu.governor.as_deref().unwrap_or("N/A"),
        opt_or(gpu.duty_cycle_pct, "N/A", |d| format!("{:.1}%", d)),
        opt_or(gpu.vram_used_mb, "N/A", |v| format!("{} MB", v))
    );
}

fn write_power_fan(out: &mut String, pf: &HardwarePowerFan) {
    write_section_title(out, "HARDWARE POWER & FAN");
    let _ = writeln!(
        out,
        "  Board Power: {} | Voltage: {} | Current: {} ({})",
        opt_or(pf.board_power_watts, "N/A", |p| format!("{:.2} W", p)),
        opt_or(pf.board_voltage_v, "N/A", |v| format!("{:.2} V", v)),
        opt_or(pf.board_current_a, "N/A", |c| format!("{:.2} A", c)),
        pf.power_device.as_deref().unwrap_or("N/A")
    );
    let _ = writeln!(
        out,
        "  Fan Speed: {} ({})",
        opt_or(pf.fan_rpm, "N/A", |r| format!("{} RPM", r)),
        pf.fan_device.as_deref().unwrap_or("N/A")
    );
}

fn write_thermals(out: &mut String, t: &VentunoThermals) {
    write_section_title(out, "THERMALS (6 Consolidated Zones)");
    let celsius = |c: Option<i32>| opt_or(c, "-", |c| c.to_string());
    let _ = writeln!(
        out,
        "  CPU Gold: {}°C | CPU Silver: {}°C | GPU: {}°C | NPU: {}°C | RAM: {}°C | Board: {}°C",
        celsius(t.cpu_gold_celsius),
        celsius(t.cpu_silver_celsius),
        celsius(t.gpu_celsius),
        celsius(t.npu_nsp_celsius),
        celsius(t.ram_celsius),
        celsius(t.pmic_board_celsius)
    );
}

fn write_memory(out: &mut String, mem: &MemorySnapshot) {
    write_section_title(out, "MEMORY & TRANSFERS");
    let _ = writeln!(
        out,
        "  RAM Used: {:.2} / {:.2} GB ({:.1}%) | Available: {:.2} GB | Free: {:.2} GB",
        mem.used_bytes as f64 / 1_073_741_824.0,
        mem.total_bytes as f64 / 1_073_741_824.0,
        if mem.total_bytes > 0 {
            (mem.used_bytes as f64 / mem.total_bytes as f64) * 100.0
        } else {
            0.0
        },
        mem.available_bytes as f64 / 1_073_741_824.0,
        mem.free_bytes as f64 / 1_073_741_824.0
    );
    if mem.swap_total_bytes > 0 {
        let _ = writeln!(
            out,
            "  Swap Used: {:.1} / {:.1} MB",
            mem.swap_used_bytes as f64 / 1_048_576.0,
            mem.swap_total_bytes as f64 / 1_048_576.0
        );
    }
    if let Some(ref zram) = mem.zram {
        let _ = writeln!(
            out,
            "  ZRAM: {:.1} MB compressed -> {:.1} MB orig (Limit: {:.1} MB)",
            zram.compr_data_size as f64 / 1_048_576.0,
            zram.orig_data_size as f64 / 1_048_576.0,
            zram.limit as f64 / 1_048_576.0
        );
    }
    let Some(ref tr) = mem.transfers else {
        return;
    };
    let _ = writeln!(
        out,
        "  Page Transfers: In {:.1} KB/s | Out {:.1} KB/s | Faults: {:.0}/s (Major: {:.1}/s)",
        tr.page_in_bytes_per_sec / 1024.0,
        tr.page_out_bytes_per_sec / 1024.0,
        tr.page_faults_per_sec,
        tr.major_faults_per_sec
    );
    if let (Some(p_cpu), Some(p_mem), Some(p_io)) = (
        tr.psi_cpu_some_avg10,
        tr.psi_mem_some_avg10,
        tr.psi_io_some_avg10,
    ) {
        let _ = writeln!(
            out,
            "  PSI (some avg10): CPU {:.2}% | Mem {:.2}% | IO {:.2}%",
            p_cpu, p_mem, p_io
        );
    }
    if let Some(icc_bw) = tr.icc_mem_noc_peak_kbps {
        let _ = writeln!(
            out,
            "  Qualcomm Interconnect Peak BW: {:.1} MB/s",
            icc_bw as f64 / 1024.0
        );
    }
}

fn gb(bytes: u64) -> f64 {
    bytes as f64 / 1_073_741_824.0
}

fn write_storage(out: &mut String, st: &StorageSnapshot) {
    write_section_title(out, "BUILT-IN STORAGE & I/O");
    let _ = writeln!(
        out,
        "  Drive: {} | Capacity: {:.1} GB | RootFS Used: {:.1} / {:.1} GB ({:.1}%)",
        st.primary_device,
        gb(st.device_capacity_bytes),
        gb(st.root_used_bytes),
        gb(st.root_total_bytes),
        st.root_used_pct
    );
    let _ = writeln!(
        out,
        "  I/O Rate: Read {:.2} MB/s ({:.0} IOPS) | Write {:.2} MB/s ({:.0} IOPS) | Active Util: {:.1}% | Wear: {}",
        st.read_bytes_per_sec / 1_048_576.0,
        st.read_iops,
        st.write_bytes_per_sec / 1_048_576.0,
        st.write_iops,
        st.util_pct,
        st.emmc_life_time.as_deref().unwrap_or("N/A")
    );
    for d in &st.drives {
        write_drive(out, d, &st.primary_device);
    }
}

/// The lines of one drive: only its other mounts for the primary (root) drive, otherwise its
/// facts, mounts and I/O rates.
fn write_drive(out: &mut String, d: &DriveSnapshot, primary_device: &str) {
    let other_mounts: Vec<String> = d
        .mounts
        .iter()
        .filter(|m| m.mount_point != "/")
        .map(|m| {
            format!(
                "{} {:.1} / {:.1} GB ({:.1}%)",
                m.mount_point,
                gb(m.used_bytes),
                gb(m.total_bytes),
                m.used_pct
            )
        })
        .collect();
    if d.device == primary_device {
        if !other_mounts.is_empty() {
            let _ = writeln!(out, "  Other Mounts: {}", other_mounts.join(" | "));
        }
        return;
    }
    let kind = match d.kind.as_str() {
        "nvme" => "NVMe".to_string(),
        "emmc" => "eMMC".to_string(),
        "sd" => "SD".to_string(),
        other => other.to_string(),
    };
    let mut facts = vec![kind];
    facts.extend(d.model.clone());
    facts.extend(d.firmware.as_ref().map(|f| format!("fw {}", f)));
    let _ = writeln!(
        out,
        "  Drive: {} ({}) | Capacity: {:.1} GB | {}",
        d.device,
        facts.join(", "),
        gb(d.capacity_bytes),
        if other_mounts.is_empty() {
            "not mounted".to_string()
        } else {
            format!("Mounts: {}", other_mounts.join(" | "))
        }
    );
    let mut io = format!(
        "  I/O Rate: Read {:.2} MB/s ({:.0} IOPS) | Write {:.2} MB/s ({:.0} IOPS) | Active Util: {:.1}%",
        d.read_bytes_per_sec / 1_048_576.0,
        d.read_iops,
        d.write_bytes_per_sec / 1_048_576.0,
        d.write_iops,
        d.util_pct
    );
    if let Some(t) = d.temp_c {
        io.push_str(&format!(" | Temp: {:.1}°C", t));
        if let Some(max) = d.temp_max_c {
            io.push_str(&format!(" (warn {:.0}°C)", max));
        }
    }
    if let Some(link) = &d.pcie_link {
        io.push_str(&format!(
            " | PCIe: {} x{} of {} x{}{}",
            link.speed,
            link.width,
            link.max_speed,
            link.max_width,
            if link.degraded { " (DEGRADED)" } else { "" }
        ));
    }
    let _ = writeln!(out, "{}", io);
}

fn write_network(out: &mut String, net: &NetworkSnapshot) {
    write_section_title(out, "NETWORK INTERFACES (Ethernet & WLAN)");
    for iface in &net.interfaces {
        let extra = if iface.kind == "wlan" {
            format!(
                " | Quality: {:?}/70 | Signal: {:?} dBm",
                iface.link_quality.unwrap_or(0),
                iface.signal_dbm.unwrap_or(0)
            )
        } else {
            format!(
                " | Speed: {} Mbps",
                opt_or(iface.speed_mbps, "N/A", |s| s.to_string())
            )
        };
        let _ = writeln!(
            out,
            "  {} ({}, {}): RX {:.2} MB/s ({:.1} MB total) | TX {:.2} MB/s ({:.1} MB total){}",
            iface.name,
            iface.kind,
            if iface.is_up { "UP" } else { "DOWN" },
            iface.rx_bytes_per_sec / 1_048_576.0,
            iface.rx_bytes as f64 / 1_048_576.0,
            iface.tx_bytes_per_sec / 1_048_576.0,
            iface.tx_bytes as f64 / 1_048_576.0,
            extra
        );
    }
}

fn write_diagnostics(out: &mut String, diag: &AiDiagnostics) {
    write_section_title(out, "AI DIAGNOSTICS");
    let _ = writeln!(out, "  {}", diag.summary);
    if !diag.active_bottlenecks.is_empty() {
        let _ = writeln!(
            out,
            "  Active Bottlenecks: {}",
            diag.active_bottlenecks.join(", ")
        );
    }
    for rec in &diag.recommendations {
        let _ = writeln!(out, "  Recommendation: {}", rec);
    }
}

fn write_tracked_processes(out: &mut String, procs: &[ProcessAffinityProfile]) {
    write_section_title(out, "TRACKED PROCESSES & CORE PLACEMENT");
    for p in procs {
        let _ = writeln!(
            out,
            "  PID {}: {} (CPU: {:.1}% [Big: {:.1}%, Little: {:.1}%], RSS: {} MB, Threads: {})",
            p.pid,
            p.name,
            p.cpu_pct,
            p.big_cores_cpu_pct,
            p.little_cores_cpu_pct,
            p.rss_mb,
            p.thread_count
        );
        let _ = writeln!(
            out,
            "    Core Distribution: Big (Gold/Prime): {} threads | Little (Silver): {} threads",
            p.big_cores_count, p.little_cores_count
        );
        for t in &p.threads {
            let _ = writeln!(
                out,
                "      TID {}: {} -> Core {} ({})",
                t.tid,
                t.name,
                t.cpu_core,
                get_core_cluster_label(t.cpu_core)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_cache::EnvGuard;
    use crate::test_support::{assert_golden, fixture_snapshot, fixture_sysfs_root};

    /// The whole `--oneshot` report for the full fixture snapshot. The fake sysfs root serves
    /// the per-core max frequencies that `get_core_cluster_label` reads for the thread lines.
    #[test]
    fn test_format_oneshot_matches_golden() {
        let root = fixture_sysfs_root();
        let _guard = EnvGuard::set_root(root.path());
        assert_golden("oneshot", &format_oneshot(&fixture_snapshot()));
    }
}
