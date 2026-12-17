// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

//! AI-focused diagnostic layer: synthesizes health, bottlenecks, NPU state and recommendations
//! from the board's raw counters (CPU, Hexagon v75 NPU, Adreno 623 GPU, LPDDR5 memory/PSI, eMMC,
//! Ethernet/Wi-Fi, thermals and the STM32H5 action brain).

use crate::action_brain::ActionBrainSnapshot;
use crate::hardware::{
    AdrenoGpuMetrics, HardwarePowerFan, NetworkSnapshot, StorageSnapshot, VentunoThermals,
};
use crate::hexagon::HexagonNpuSnapshot;
use crate::snapshot::{CpuSnapshot, MemorySnapshot};
use serde::Serialize;

const THERMAL_THROTTLE_LIMIT_C: i32 = 85;

/// High-level AI-focused diagnostic synthesis computed from board telemetry.
#[derive(Debug, Clone, Serialize, Default)]
pub struct AiDiagnostics {
    /// Overall board health classification: "nominal", "elevated", "warning", or "critical"
    pub health_status: String,
    /// Active subsystem bottleneck identifiers
    pub active_bottlenecks: Vec<String>,
    /// Hexagon v75 HTP NPU operational state: "active_inference", "model_loaded_idle", "throttled", "idle_online", or "offline"
    pub npu_status: String,
    /// Minimum thermal margin (in °C) below the 85°C silicon throttle threshold
    pub thermal_headroom_c: Option<i32>,
    /// Power efficiency metric (e.g. tok/s/W during LLM generation, or net power delta)
    pub power_efficiency: Option<String>,
    /// Single-sentence diagnostic summary suitable for LLM reasoning context
    pub summary: String,
    /// Actionable tuning or remediation recommendations
    pub recommendations: Vec<String>,
}

/// Synthesize [`AiDiagnostics`] from subsystem telemetry snapshots.
#[allow(clippy::too_many_arguments)]
pub fn compute_ai_diagnostics(
    cpu: &CpuSnapshot,
    memory: &MemorySnapshot,
    gpu: &AdrenoGpuMetrics,
    hexagon_npu: &HexagonNpuSnapshot,
    action_brain: &ActionBrainSnapshot,
    thermals: &VentunoThermals,
    power_fan: &HardwarePowerFan,
    storage: &StorageSnapshot,
    network: &NetworkSnapshot,
) -> AiDiagnostics {
    let mut bottlenecks = Vec::new();
    let mut recommendations = Vec::new();
    let mut severity = 0u8; // 0 = nominal, 1 = elevated, 2 = warning, 3 = critical

    // 1. CPU & I/O Wait assessment
    if cpu.total_load_pct >= 90.0 {
        bottlenecks.push("cpu_saturation".to_string());
        severity = severity.max(2);
        recommendations.push(
            "CPU utilization >=90%; offload matrix/LLM layers to Hexagon HTP0 (-dev HTP0 -ngl 99) or Adreno GPU."
                .to_string(),
        );
    } else if cpu.total_load_pct >= 75.0 {
        severity = severity.max(1);
    }

    if cpu.iowait_pct >= 20.0 {
        bottlenecks.push("cpu_iowait_stall".to_string());
        severity = severity.max(2);
        recommendations.push(
            "High CPU iowait (>=20%); inspect eMMC writeback or mmap model loading stalls."
                .to_string(),
        );
    }

    // 2. Hexagon NPU assessment
    let npu_throttled = hexagon_npu.throttle_level.unwrap_or(0) > 0;
    let npu_has_procs = !hexagon_npu.active_processes.is_empty();
    let npu_active_infer = !hexagon_npu.activity_status.starts_with("Idle")
        && !hexagon_npu.activity_status.starts_with("Offline");

    let npu_status = if !hexagon_npu.remoteproc_state.eq_ignore_ascii_case("running")
        && !hexagon_npu
            .remoteproc_state
            .eq_ignore_ascii_case("attached")
    {
        "offline".to_string()
    } else if npu_throttled {
        bottlenecks.push("npu_thermal_throttling".to_string());
        severity = severity.max(3);
        recommendations.push(
            "Hexagon CDSP thermal cooling state > 0; verify EMC2305 PWM fan RPM and heatsink airflow."
                .to_string(),
        );
        "throttled".to_string()
    } else if npu_active_infer {
        "active_inference".to_string()
    } else if npu_has_procs || hexagon_npu.vram_allocated_mb.unwrap_or(0) > 0 {
        "model_loaded_idle".to_string()
    } else {
        "idle_online".to_string()
    };

    // Check if NPU process has excessive little-core thread placement during inference
    for proc in &hexagon_npu.active_processes {
        if proc.little_cores_cpu_pct > proc.big_cores_cpu_pct && proc.polling_cpu_pct > 25.0 {
            bottlenecks.push("npu_host_thread_on_silver_cores".to_string());
            severity = severity.max(1);
            recommendations.push(format!(
                "Process {} (PID {}) is scheduling host polling threads on Silver A55 cores; pin to Gold/Prime cores 0-3 (taskset -c 0-3).",
                proc.name, proc.pid
            ));
        }
    }

    // 3. Adreno 623 GPU assessment
    if let Some(gpu_busy) = gpu.duty_cycle_pct {
        if gpu_busy >= 90.0 {
            bottlenecks.push("gpu_saturation".to_string());
            severity = severity.max(2);
        } else if gpu_busy >= 70.0 {
            severity = severity.max(1);
        }
    }

    // 4. Memory, Swap & PSI assessment
    let ram_usage_pct = if memory.total_bytes > 0 {
        (memory.used_bytes as f64 / memory.total_bytes as f64) * 100.0
    } else {
        0.0
    };
    if ram_usage_pct >= 90.0 {
        bottlenecks.push("memory_pressure_critical".to_string());
        severity = severity.max(3);
        recommendations.push(
            "Unified LPDDR5 RAM usage >=90%; risk of OOM or FastRPC DMA-BUF allocation failure."
                .to_string(),
        );
    } else if ram_usage_pct >= 80.0 {
        bottlenecks.push("memory_pressure_elevated".to_string());
        severity = severity.max(1);
    }

    if let Some(ref transfers) = memory.transfers {
        if let Some(psi_mem) = transfers.psi_mem_some_avg10 {
            if psi_mem >= 10.0 {
                bottlenecks.push("memory_psi_stall".to_string());
                severity = severity.max(2);
            }
        }
        if transfers.major_faults_per_sec >= 50.0 {
            bottlenecks.push("major_page_fault_thrashing".to_string());
            severity = severity.max(2);
        }
    }

    // 5. Storage Capacity & I/O assessment
    let avail_mb = storage.root_available_bytes / 1_048_576;
    if storage.root_used_pct >= 95.0 {
        bottlenecks.push("storage_capacity_critical".to_string());
        severity = severity.max(3);
        recommendations.push(format!(
            "Root filesystem on {} is {:.1}% full ({} MB available); prune old logs/models immediately.",
            storage.primary_device, storage.root_used_pct, avail_mb
        ));
    } else if storage.root_used_pct >= 85.0 {
        bottlenecks.push("storage_capacity_high".to_string());
        severity = severity.max(1);
        recommendations.push(format!(
            "Root filesystem on {} is {:.1}% full ({} MB free).",
            storage.primary_device, storage.root_used_pct, avail_mb
        ));
    }
    if storage.util_pct >= 85.0 {
        bottlenecks.push("storage_io_saturation".to_string());
        severity = severity.max(2);
    }
    // Other drives (NVMe data drive and the non-root eMMC partitions): usage, I/O, NVMe health
    for drive in &storage.drives {
        for m in &drive.mounts {
            if m.mount_point == "/" || m.total_bytes == 0 {
                continue;
            }
            let avail_mb = m.available_bytes / 1_048_576;
            if m.used_pct >= 95.0 {
                bottlenecks.push(format!("storage_capacity_critical_{}", m.partition));
                severity = severity.max(3);
                recommendations.push(format!(
                    "{} on {} is {:.1}% full ({} MB available); free space there.",
                    m.mount_point, m.partition, m.used_pct, avail_mb
                ));
            } else if m.used_pct >= 85.0 {
                bottlenecks.push(format!("storage_capacity_high_{}", m.partition));
                severity = severity.max(1);
                recommendations.push(format!(
                    "{} on {} is {:.1}% full ({} MB free).",
                    m.mount_point, m.partition, m.used_pct, avail_mb
                ));
            }
        }
        if drive.device != storage.primary_device && drive.util_pct >= 85.0 {
            bottlenecks.push(format!("storage_io_saturation_{}", drive.device));
            severity = severity.max(2);
        }
        if let Some(t) = drive.temp_c {
            if drive.temp_crit_c.is_some_and(|c| t >= c) {
                bottlenecks.push(format!("nvme_temp_critical_{}", drive.device));
                severity = severity.max(3);
                recommendations.push(format!(
                    "NVMe {} is at {:.0}C, at or above its critical limit; stop sustained writes and add cooling.",
                    drive.device, t
                ));
            } else if let Some(max) = drive.temp_max_c.filter(|m| t >= *m - 10.0) {
                let at_limit = t >= max;
                bottlenecks.push(format!(
                    "nvme_temp_{}_{}",
                    if at_limit { "high" } else { "elevated" },
                    drive.device
                ));
                severity = severity.max(if at_limit { 2 } else { 1 });
                recommendations.push(format!(
                    "NVMe {} is at {:.0}C (warning limit {:.0}C); the drive throttles near the limit, a heatsink helps.",
                    drive.device, t, max
                ));
            }
        }
        if let Some(link) = drive.pcie_link.as_ref().filter(|l| l.degraded) {
            bottlenecks.push(format!("pcie_link_degraded_{}", drive.device));
            severity = severity.max(1);
            recommendations.push(format!(
                "NVMe {} PCIe link runs at {} x{} of {} x{}; throughput is capped. Reseat the drive or check the slot after a clean power-off.",
                drive.device, link.speed, link.width, link.max_speed, link.max_width
            ));
        }
    }

    // 6. Network assessment
    for iface in &network.interfaces {
        if iface.rx_errors > 0 || iface.tx_errors > 0 {
            bottlenecks.push(format!("network_errors_{}", iface.name));
            severity = severity.max(1);
        }
        if let Some(rssi) = iface.signal_dbm {
            if iface.is_up && rssi < -80 {
                bottlenecks.push(format!("wifi_weak_signal_{}", iface.name));
                severity = severity.max(1);
                recommendations.push(format!(
                    "WLAN {} signal is weak ({} dBm); prefer 2.5GbE end0 for low-latency MCP/LLM streaming.",
                    iface.name, rssi
                ));
            }
        }
    }

    // 7. Thermals & Headroom assessment
    let peak_temp = [
        thermals.cpu_gold_celsius,
        thermals.cpu_silver_celsius,
        thermals.gpu_celsius,
        thermals.npu_nsp_celsius,
        thermals.ram_celsius,
        thermals.pmic_board_celsius,
        hexagon_npu.silicon_thermals.peak_celsius,
    ]
    .into_iter()
    .flatten()
    .max();

    let thermal_headroom_c = peak_temp.map(|t| THERMAL_THROTTLE_LIMIT_C - t);
    if let Some(peak) = peak_temp {
        if peak >= THERMAL_THROTTLE_LIMIT_C {
            bottlenecks.push("silicon_thermal_limit_reached".to_string());
            severity = severity.max(3);
        } else if peak >= 75 {
            bottlenecks.push("silicon_temperature_high".to_string());
            severity = severity.max(2);
        }
    }

    // 8. Action Brain assessment
    if !action_brain.router_socket_active || action_brain.serial_device == "Not Connected" {
        bottlenecks.push("action_brain_link_inactive".to_string());
        severity = severity.max(1);
    }

    // 9. Power efficiency calculation
    let total_gen_tps: f64 = hexagon_npu
        .active_processes
        .iter()
        .filter_map(|p| p.engine_metrics.as_ref())
        .map(|m| m.decode_tokens_per_sec as f64)
        .sum();

    let power_efficiency = match (power_fan.board_power_watts, total_gen_tps > 0.0) {
        (Some(watts), true) if watts > 0.1 => Some(format!(
            "{:.2} tok/s/W ({:.1} tok/s @ {:.1}W)",
            total_gen_tps / watts,
            total_gen_tps,
            watts
        )),
        (Some(watts), _) => Some(format!(
            "{:.2}W total ({:+.2}W net above idle)",
            watts, power_fan.power_above_idle_watts
        )),
        _ => None,
    };

    let health_status = match severity {
        0 => "nominal",
        1 => "elevated",
        2 => "warning",
        _ => "critical",
    }
    .to_string();

    let summary = format!(
        "Health={}: CPU {:.1}% (iowait {:.1}%), NPU={} (VRAM {}MB, GLINK {}/s), GPU {}MHz ({:.0}% busy), RAM {:.1}% ({:.1}/{:.1}GB), Disk util {:.0}%, Power {}, Peak Temp {}°C.",
        health_status.to_uppercase(),
        cpu.total_load_pct,
        cpu.iowait_pct,
        npu_status,
        hexagon_npu.vram_allocated_mb.unwrap_or(0),
        hexagon_npu.glink_interrupts_per_sec.unwrap_or(0),
        gpu.cur_freq_mhz.unwrap_or(0),
        gpu.duty_cycle_pct.unwrap_or(0.0),
        ram_usage_pct,
        memory.used_bytes as f64 / 1_073_741_824.0,
        memory.total_bytes as f64 / 1_073_741_824.0,
        storage.util_pct,
        power_fan
            .board_power_watts
            .map(|w| format!("{:.1}W", w))
            .unwrap_or_else(|| "N/A".to_string()),
        peak_temp
            .map(|t| t.to_string())
            .unwrap_or_else(|| "N/A".to_string()),
    );

    AiDiagnostics {
        health_status,
        active_bottlenecks: bottlenecks,
        npu_status,
        thermal_headroom_c,
        power_efficiency,
        summary,
        recommendations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{DriveMount, DriveSnapshot, PcieLink};

    fn diagnose(storage: &StorageSnapshot) -> AiDiagnostics {
        let cpu = CpuSnapshot {
            total_load_pct: 1.0,
            big_cluster_load_pct: 1.0,
            little_cluster_load_pct: 1.0,
            per_core_pct: Vec::new(),
            per_core_freq_mhz: Vec::new(),
            clusters: Vec::new(),
            user_pct: 1.0,
            system_pct: 0.0,
            iowait_pct: 0.0,
            idle_pct: 99.0,
        };
        let memory = MemorySnapshot {
            total_bytes: 16 << 30,
            used_bytes: 2 << 30,
            available_bytes: 14 << 30,
            free_bytes: 12 << 30,
            swap_total_bytes: 0,
            swap_used_bytes: 0,
            zram: None,
            transfers: None,
        };
        let thermals = VentunoThermals {
            cpu_gold_celsius: Some(40),
            cpu_silver_celsius: Some(40),
            gpu_celsius: Some(40),
            npu_nsp_celsius: Some(40),
            ram_celsius: Some(40),
            pmic_board_celsius: Some(40),
            raw_zones: std::collections::HashMap::new(),
        };
        compute_ai_diagnostics(
            &cpu,
            &memory,
            &AdrenoGpuMetrics::default(),
            &HexagonNpuSnapshot::default(),
            &ActionBrainSnapshot::default(),
            &thermals,
            &HardwarePowerFan::default(),
            storage,
            &NetworkSnapshot::default(),
        )
    }

    fn nvme_drive(used_pct: f32, temp_c: f32, width: u8) -> DriveSnapshot {
        DriveSnapshot {
            device: "nvme0n1".to_string(),
            kind: "nvme".to_string(),
            mounts: vec![DriveMount {
                mount_point: "/data".to_string(),
                partition: "nvme0n1p1".to_string(),
                fs_type: "ext4".to_string(),
                total_bytes: 491_106_508_800,
                used_bytes: (491_106_508_800f64 * used_pct as f64 / 100.0) as u64,
                available_bytes: (491_106_508_800f64 * (100.0 - used_pct as f64) / 100.0) as u64,
                used_pct,
            }],
            temp_c: Some(temp_c),
            temp_max_c: Some(89.85),
            temp_crit_c: Some(94.85),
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

    fn storage_with(drive: DriveSnapshot) -> StorageSnapshot {
        StorageSnapshot {
            primary_device: "mmcblk0".to_string(),
            drives: vec![drive],
            ..StorageSnapshot::default()
        }
    }

    #[test]
    fn test_healthy_nvme_adds_no_bottleneck() {
        let d = diagnose(&storage_with(nvme_drive(1.0, 41.0, 4)));
        assert!(
            !d.active_bottlenecks.iter().any(|b| b.contains("nvme")),
            "{:?}",
            d.active_bottlenecks
        );
    }

    #[test]
    fn test_nvme_full_hot_and_narrow_link() {
        let d = diagnose(&storage_with(nvme_drive(96.0, 90.0, 1)));
        for id in [
            "storage_capacity_critical_nvme0n1p1",
            "nvme_temp_high_nvme0n1",
            "pcie_link_degraded_nvme0n1",
        ] {
            assert!(d.active_bottlenecks.iter().any(|b| b == id), "{id}");
        }
        assert_eq!(d.health_status, "critical");
        assert!(d
            .recommendations
            .iter()
            .any(|r| r.contains("x1 of 16.0 GT/s x4")));
    }

    #[test]
    fn test_nvme_elevated_temperature_below_limit() {
        let d = diagnose(&storage_with(nvme_drive(50.0, 81.0, 4)));
        assert!(d
            .active_bottlenecks
            .iter()
            .any(|b| b == "nvme_temp_elevated_nvme0n1"));
        assert!(!d.active_bottlenecks.iter().any(|b| b.contains("capacity")));
    }
}
