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
