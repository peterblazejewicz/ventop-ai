// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

//! Plain-text one-shot report (`--oneshot`).

use std::fmt::Write as _;

use super::types::VentopSnapshot;

/// Format a snapshot as the human-readable `--oneshot` report.
pub fn format_oneshot(s: &VentopSnapshot) -> String {
    let mut out = String::new();

    let _ = writeln!(
        out,
        "================================================================================"
    );
    let _ = writeln!(
        out,
        "  VENTOP-AI TELEMETRY SNAPSHOT - {} ({})",
        s.host.board, s.host.soc
    );
    let _ = writeln!(
        out,
        "================================================================================"
    );
    let _ = writeln!(
        out,
        "Kernel: {} | Arch: {} | Uptime: {}s",
        s.host.kernel, s.host.architecture, s.stats.uptime_secs
    );
    let _ = writeln!(
        out,
        "Load Avg: {:.2}, {:.2}, {:.2}",
        s.stats.load_avg_1m, s.stats.load_avg_5m, s.stats.load_avg_15m
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "--- CPU CLUSTERS (8 Cores) ---");
    for cluster in &s.cpu.clusters {
        let _ = writeln!(
            out,
            "  {}: {} MHz [governor: {}]",
            cluster.name, cluster.cur_freq_mhz, cluster.governor
        );
    }
    let _ = writeln!(
        out,
        "  Total CPU Load: {:.1}% (User: {:.1}%, Sys: {:.1}%, IOWait: {:.1}%, Idle: {:.1}%)",
        s.cpu.total_load_pct, s.cpu.user_pct, s.cpu.system_pct, s.cpu.iowait_pct, s.cpu.idle_pct
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "--- THE AI BRAIN: Qualcomm Hexagon NPU (40 TOPS) ---");
    let _ = writeln!(
        out,
        "  Core: {} ({}) | Activity: {} | GLINK IRQs: {}/s",
        s.hexagon_npu.core_id,
        s.hexagon_npu.arch_version,
        s.hexagon_npu.activity_status,
        s.hexagon_npu.glink_interrupts_per_sec.unwrap_or(0)
    );
    let _ = writeln!(
        out,
        "  Silicon Units: {}x HW Threads | {}x HVX (1024-bit) | {}x HMX Matrix | {} MB VTCM",
        s.hexagon_npu.hw_threads,
        s.hexagon_npu.hvx_units,
        s.hexagon_npu.hmx_units,
        s.hexagon_npu.vtcm_sram_mb
    );
    let therm = &s.hexagon_npu.silicon_thermals;
    let _ = writeln!(
        out,
        "  Silicon Thermals: Core/HVX: {} | Matrix: {} | VTCM: {} (Peak: {})",
        therm
            .core_vector_celsius
            .map(|t| format!("{}°C", t))
            .unwrap_or_else(|| "-".to_string()),
        therm
            .matrix_hmx_celsius
            .map(|t| format!("{}°C", t))
            .unwrap_or_else(|| "-".to_string()),
        therm
            .vtcm_sram_celsius
            .map(|t| format!("{}°C", t))
            .unwrap_or_else(|| "-".to_string()),
        therm
            .peak_celsius
            .map(|t| format!("{}°C", t))
            .unwrap_or_else(|| "-".to_string())
    );
    let vram_type = if s.hexagon_npu.vram_is_estimated {
        "RSS estimated"
    } else {
        "DMA-BUF"
    };
    let vram_str = s
        .hexagon_npu
        .vram_allocated_mb
        .map(|m| format!("{} MB", m))
        .unwrap_or_else(|| {
            if s.hexagon_npu.is_available {
                "Dynamic".to_string()
            } else {
                "N/A".to_string()
            }
        });
    let throttle_str = s
        .hexagon_npu
        .throttle_level
        .map(|t| format!("{}/4", t))
        .unwrap_or_else(|| "N/A".to_string());
    let _ = writeln!(
        out,
        "  Status: {} | VRAM Allocated ({}): {} | Throttle Level: {}",
        s.hexagon_npu.remoteproc_state, vram_type, vram_str, throttle_str
    );
    if s.hexagon_npu.power_above_idle_w > 0.0 {
        let _ = writeln!(
            out,
            "  Inference Power: +{:.1} W above idle (baseline: {:.1} W)",
            s.hexagon_npu.power_above_idle_w, s.hexagon_npu.power_idle_baseline_w
        );
    }
    if s.hexagon_npu.polling_cpu_pct > 0.0 {
        let _ = writeln!(
            out,
            "  Polling Host CPU: {:.1}%",
            s.hexagon_npu.polling_cpu_pct
        );
    }
    if !s.hexagon_npu.active_processes.is_empty() {
        let _ = writeln!(out, "  Active FastRPC Workloads:");
        for p in &s.hexagon_npu.active_processes {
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
            let _ = writeln!(out,
                "      Offload: dev={} | layers={:?} | threads={:?} | flash_attn={} | ctx={:?} | port={:?}{}",
                p.device,
                p.n_gpu_layers,
                p.n_threads,
                p.flash_attn,
                p.context_size,
                p.port,
                poll_str
            );
            if let Some(ref em) = p.engine_metrics {
                let _ = writeln!(out,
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
    } else {
        let _ = writeln!(out, "  Active FastRPC Workloads: None");
    }
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "--- THE ACTION BRAIN: STM32H5 Real-Time Coprocessor ---"
    );
    let _ = writeln!(
        out,
        "  MCU: {} | RTOS: {}",
        s.action_brain.mcu_model, s.action_brain.rtos
    );
    let _ = writeln!(
        out,
        "  Serial Link: {} ({} baud) | router.sock: {}",
        s.action_brain.serial_device,
        s.action_brain.baudrate,
        if s.action_brain.router_socket_active {
            "ACTIVE"
        } else {
            "INACTIVE"
        }
    );
    if !s.action_brain.can_interfaces.is_empty() {
        let _ = write!(out, "  CAN Interfaces: ");
        for can in &s.action_brain.can_interfaces {
            let _ = write!(
                out,
                "{}: {}  ",
                can.name,
                if can.is_up { "UP" } else { "DOWN" }
            );
        }
        let _ = writeln!(out);
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "--- ADRENO 623 GPU ---");
    let clock_str = s
        .gpu
        .cur_freq_mhz
        .map(|f| format!("{} MHz", f))
        .unwrap_or_else(|| "N/A".to_string());
    let duty_str = s
        .gpu
        .duty_cycle_pct
        .map(|d| format!("{:.1}%", d))
        .unwrap_or_else(|| "N/A".to_string());
    let gpu_vram_str = s
        .gpu
        .vram_used_mb
        .map(|v| format!("{} MB", v))
        .unwrap_or_else(|| "N/A".to_string());
    let _ = writeln!(
        out,
        "  Clock: {} | Governor: {} | Busy: {} | VRAM: {}",
        clock_str,
        s.gpu.governor.as_deref().unwrap_or("N/A"),
        duty_str,
        gpu_vram_str
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "--- HARDWARE POWER & FAN ---");
    let pwr_str = s
        .power_fan
        .board_power_watts
        .map(|p| format!("{:.2} W", p))
        .unwrap_or_else(|| "N/A".to_string());
    let volt_str = s
        .power_fan
        .board_voltage_v
        .map(|v| format!("{:.2} V", v))
        .unwrap_or_else(|| "N/A".to_string());
    let curr_str = s
        .power_fan
        .board_current_a
        .map(|c| format!("{:.2} A", c))
        .unwrap_or_else(|| "N/A".to_string());
    let _ = writeln!(
        out,
        "  Board Power: {} | Voltage: {} | Current: {} ({})",
        pwr_str,
        volt_str,
        curr_str,
        s.power_fan.power_device.as_deref().unwrap_or("N/A")
    );
    let _ = writeln!(
        out,
        "  Fan Speed: {} ({})",
        s.power_fan
            .fan_rpm
            .map(|r| format!("{} RPM", r))
            .unwrap_or_else(|| "N/A".to_string()),
        s.power_fan.fan_device.as_deref().unwrap_or("N/A")
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "--- THERMALS (6 Consolidated Zones) ---");
    let _ = writeln!(
        out,
        "  CPU Gold: {}°C | CPU Silver: {}°C | GPU: {}°C | NPU: {}°C | RAM: {}°C | Board: {}°C",
        s.thermals
            .cpu_gold_celsius
            .map(|t| t.to_string())
            .unwrap_or_else(|| "-".to_string()),
        s.thermals
            .cpu_silver_celsius
            .map(|t| t.to_string())
            .unwrap_or_else(|| "-".to_string()),
        s.thermals
            .gpu_celsius
            .map(|t| t.to_string())
            .unwrap_or_else(|| "-".to_string()),
        s.thermals
            .npu_nsp_celsius
            .map(|t| t.to_string())
            .unwrap_or_else(|| "-".to_string()),
        s.thermals
            .ram_celsius
            .map(|t| t.to_string())
            .unwrap_or_else(|| "-".to_string()),
        s.thermals
            .pmic_board_celsius
            .map(|t| t.to_string())
            .unwrap_or_else(|| "-".to_string())
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "--- MEMORY & TRANSFERS ---");
    let _ = writeln!(
        out,
        "  RAM Used: {:.2} / {:.2} GB ({:.1}%) | Available: {:.2} GB | Free: {:.2} GB",
        s.memory.used_bytes as f64 / 1_073_741_824.0,
        s.memory.total_bytes as f64 / 1_073_741_824.0,
        if s.memory.total_bytes > 0 {
            (s.memory.used_bytes as f64 / s.memory.total_bytes as f64) * 100.0
        } else {
            0.0
        },
        s.memory.available_bytes as f64 / 1_073_741_824.0,
        s.memory.free_bytes as f64 / 1_073_741_824.0
    );
    if s.memory.swap_total_bytes > 0 {
        let _ = writeln!(
            out,
            "  Swap Used: {:.1} / {:.1} MB",
            s.memory.swap_used_bytes as f64 / 1_048_576.0,
            s.memory.swap_total_bytes as f64 / 1_048_576.0
        );
    }
    if let Some(ref zram) = s.memory.zram {
        let _ = writeln!(
            out,
            "  ZRAM: {:.1} MB compressed -> {:.1} MB orig (Limit: {:.1} MB)",
            zram.compr_data_size as f64 / 1_048_576.0,
            zram.orig_data_size as f64 / 1_048_576.0,
            zram.limit as f64 / 1_048_576.0
        );
    }
    if let Some(ref tr) = s.memory.transfers {
        let _ =
            writeln!(out,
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
    let _ = writeln!(out);
    let _ = writeln!(out, "--- BUILT-IN STORAGE & I/O ---");
    let _ = writeln!(
        out,
        "  Drive: {} | Capacity: {:.1} GB | RootFS Used: {:.1} / {:.1} GB ({:.1}%)",
        s.storage.primary_device,
        s.storage.device_capacity_bytes as f64 / 1_073_741_824.0,
        s.storage.root_used_bytes as f64 / 1_073_741_824.0,
        s.storage.root_total_bytes as f64 / 1_073_741_824.0,
        s.storage.root_used_pct
    );
    let _ = writeln!(out,
        "  I/O Rate: Read {:.2} MB/s ({:.0} IOPS) | Write {:.2} MB/s ({:.0} IOPS) | Active Util: {:.1}% | Wear: {}",
        s.storage.read_bytes_per_sec / 1_048_576.0,
        s.storage.read_iops,
        s.storage.write_bytes_per_sec / 1_048_576.0,
        s.storage.write_iops,
        s.storage.util_pct,
        s.storage.emmc_life_time.as_deref().unwrap_or("N/A")
    );
    let gb = |b: u64| b as f64 / 1_073_741_824.0;
    for d in &s.storage.drives {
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
        if d.device == s.storage.primary_device {
            if !other_mounts.is_empty() {
                let _ = writeln!(out, "  Other Mounts: {}", other_mounts.join(" | "));
            }
            continue;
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
    let _ = writeln!(out);
    let _ = writeln!(out, "--- NETWORK INTERFACES (Ethernet & WLAN) ---");
    for iface in &s.network.interfaces {
        let extra = if iface.kind == "wlan" {
            format!(
                " | Quality: {:?}/70 | Signal: {:?} dBm",
                iface.link_quality.unwrap_or(0),
                iface.signal_dbm.unwrap_or(0)
            )
        } else {
            format!(
                " | Speed: {} Mbps",
                iface
                    .speed_mbps
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "N/A".to_string())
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
    let _ = writeln!(out);
    let _ = writeln!(out, "--- AI DIAGNOSTICS ---");
    let _ = writeln!(out, "  {}", s.ai_diagnostics.summary);
    if !s.ai_diagnostics.active_bottlenecks.is_empty() {
        let _ = writeln!(
            out,
            "  Active Bottlenecks: {}",
            s.ai_diagnostics.active_bottlenecks.join(", ")
        );
    }
    for rec in &s.ai_diagnostics.recommendations {
        let _ = writeln!(out, "  Recommendation: {}", rec);
    }

    if let Some(ref procs) = s.tracked_processes {
        let _ = writeln!(out);
        let _ = writeln!(out, "--- TRACKED PROCESSES & CORE PLACEMENT ---");
        for p in procs {
            let _ =
                writeln!(out,
                "  PID {}: {} (CPU: {:.1}% [Big: {:.1}%, Little: {:.1}%], RSS: {} MB, Threads: {})",
                p.pid,
                p.name,
                p.cpu_pct,
                p.big_cores_cpu_pct,
                p.little_cores_cpu_pct,
                p.rss_mb,
                p.thread_count
            );
            let _ =
                writeln!(out,
                "    Core Distribution: Big (Gold/Prime): {} threads | Little (Silver): {} threads",
                p.big_cores_count, p.little_cores_count
            );
            if !p.threads.is_empty() {
                for t in &p.threads {
                    let cluster_label = crate::hardware::get_core_cluster_label(t.cpu_core);
                    let _ = writeln!(
                        out,
                        "      TID {}: {} -> Core {} ({})",
                        t.tid, t.name, t.cpu_core, cluster_label
                    );
                }
            }
        }
    }
    let _ = writeln!(
        out,
        "================================================================================"
    );
    out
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
