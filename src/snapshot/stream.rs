// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use crate::file_cache::is_default_sysfs_root;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use edgetop_core::prof;
use sysinfo::System;

use crate::action_brain::collect_action_brain_snapshot;
use crate::diagnostics::compute_ai_diagnostics;
use crate::hardware::{
    get_adreno_gpu_metrics, get_board_name, get_consolidated_thermals, get_cpu_architecture,
    get_cpu_clusters_with_load, get_cpu_frequencies, get_hardware_power_fan,
    get_memory_transfer_metrics, get_network_snapshot, get_platform_run_facts, get_soc_model,
    get_storage_snapshot,
};
use crate::hexagon::{collect_hexagon_snapshot_with_inputs, nsp_silicon_thermals_from_raw};
use crate::sysinfo_ext::{
    get_cpu_stats, get_tracked_processes_with_predicate_opts, get_zram_info, is_ventuno_big_core,
    CpuMemSampler, CpuStats,
};

use super::types::{CpuSnapshot, HostInfo, MemorySnapshot, StatsSnapshot, VentopSnapshot};

/// CPU sampling window of a one-shot snapshot (`--json`, `--oneshot`).
const ONESHOT_WINDOW: Duration = Duration::from_millis(250);

static PREV_CPU_STATS: Mutex<Option<CpuStats>> = Mutex::new(None);

/// Reset the global previous CPU stats tracker (useful for deterministic fixture tests)
pub fn reset_prev_cpu_stats() {
    let mut lock = PREV_CPU_STATS.lock().unwrap_or_else(|e| e.into_inner());
    *lock = None;
}

/// Compute interval delta CPU percentages from current and previous /proc/stat tick counters.
/// Attributes hardware/software interrupt ticks (irq and softirq) to `system_pct`
/// so that `user_pct + system_pct + iowait_pct + idle_pct` mathematically sums to 100.0%.
pub fn compute_cpu_pct_from_stats(
    curr: &CpuStats,
    prev: Option<&CpuStats>,
) -> (f64, f64, f64, f64) {
    let (d_user, d_nice, d_system, d_idle, d_iowait, d_irq, d_softirq) = match prev {
        Some(p) => (
            curr.user.saturating_sub(p.user),
            curr.nice.saturating_sub(p.nice),
            curr.system.saturating_sub(p.system),
            curr.idle.saturating_sub(p.idle),
            curr.iowait.saturating_sub(p.iowait),
            curr.irq.saturating_sub(p.irq),
            curr.softirq.saturating_sub(p.softirq),
        ),
        None => (
            curr.user,
            curr.nice,
            curr.system,
            curr.idle,
            curr.iowait,
            curr.irq,
            curr.softirq,
        ),
    };

    let total_delta = d_user + d_nice + d_system + d_idle + d_iowait + d_irq + d_softirq;
    if total_delta == 0 {
        return (0.0, 0.0, 0.0, 100.0);
    }

    let total = total_delta as f64;
    let user_pct = ((d_user + d_nice) as f64 / total) * 100.0;
    let system_pct = ((d_system + d_irq + d_softirq) as f64 / total) * 100.0;
    let iowait_pct = (d_iowait as f64 / total) * 100.0;
    let idle_pct = (d_idle as f64 / total) * 100.0;

    (user_pct, system_pct, iowait_pct, idle_pct)
}

/// Collect a complete snapshot of all Ventuno Q Dual-Brain telemetry
pub fn collect_snapshot(
    sys: &mut System,
    cpu_mem: &mut CpuMemSampler,
    tracked_patterns: &[String],
    include_threads: bool,
) -> VentopSnapshot {
    if !tracked_patterns.is_empty() {
        crate::sysinfo_ext::refresh_tracked_processes(sys, tracked_patterns);
    }
    cpu_mem.refresh();
    // Keep the first /proc/stat sample: user/system/idle % are then measured over the window,
    // not since boot.
    *PREV_CPU_STATS.lock().unwrap_or_else(|e| e.into_inner()) = cpu_mem.cpu_stats();
    let _ = get_memory_transfer_metrics();
    let _ = get_storage_snapshot();
    let _ = get_network_snapshot();
    std::thread::sleep(ONESHOT_WINDOW);
    cpu_mem.refresh();
    if !tracked_patterns.is_empty() {
        crate::sysinfo_ext::refresh_tracked_processes(sys, tracked_patterns);
    }

    build_snapshot_internal(sys, cpu_mem, tracked_patterns, include_threads)
}

/// Fast continuous snapshot collector without sleep delay. `cpu_mem` holds this tick's
/// `/proc/stat` and `/proc/meminfo` sample (the caller refreshes it); one never refreshed gives
/// no per-core values and zero memory, and `cpu.stat` then reads `/proc/stat` itself.
pub fn collect_snapshot_continuous(
    sys: &System,
    cpu_mem: &CpuMemSampler,
    tracked_patterns: &[String],
    include_threads: bool,
) -> VentopSnapshot {
    build_snapshot_internal(sys, cpu_mem, tracked_patterns, include_threads)
}

/// Board, SoC, host name, kernel and architecture of this host, with the fixed NPU and MCU facts.
fn read_host_info() -> HostInfo {
    HostInfo {
        board: get_board_name(),
        soc: get_soc_model(),
        hostname: System::host_name().unwrap_or_else(|| "ventuno".to_string()),
        kernel: System::kernel_version().unwrap_or_else(|| "unknown".to_string()),
        architecture: get_cpu_architecture(),
        nsp_tops: 40,
        mcu_coprocessor: "STM32H5F5 Cortex-M33 @ 250MHz".to_string(),
    }
}

fn build_snapshot_internal(
    sys: &System,
    cpu_mem: &CpuMemSampler,
    tracked_patterns: &[String],
    include_threads: bool,
) -> VentopSnapshot {
    let now = SystemTime::now();
    let duration = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let timestamp_unix = duration.as_secs();
    let timestamp_unix_ms = duration.as_millis() as u64;

    // On the real root the host does not change while the tool runs: read it once.
    let host = if is_default_sysfs_root() {
        static HOST_INFO: OnceLock<HostInfo> = OnceLock::new();
        HOST_INFO.get_or_init(read_host_info).clone()
    } else {
        read_host_info()
    };

    let per_core_pct: Vec<f32> = cpu_mem.per_core_pct();
    let total_load_pct = if !per_core_pct.is_empty() {
        per_core_pct.iter().sum::<f32>() / per_core_pct.len() as f32
    } else {
        0.0
    };

    let cpu_clusters_section = prof::section("cpu.clusters");
    let clusters = get_cpu_clusters_with_load(&per_core_pct);
    let per_core_freq_mhz =
        if is_default_sysfs_root() && clusters.iter().any(|c| c.cur_freq_mhz > 0) {
            let num_cores = per_core_pct.len().max(8);
            let mut freqs = vec![0u32; num_cores];
            for cl in &clusters {
                for &core_id in &cl.cores {
                    if (core_id as usize) < freqs.len() {
                        freqs[core_id as usize] = cl.cur_freq_mhz;
                    }
                }
            }
            freqs
        } else {
            get_cpu_frequencies()
        };
    drop(cpu_clusters_section);

    let (big_cluster_load_pct, little_cluster_load_pct) = if !per_core_pct.is_empty() {
        let mut big_sum = 0.0f32;
        let mut big_count = 0usize;
        let mut little_sum = 0.0f32;
        let mut little_count = 0usize;
        for (idx, &load) in per_core_pct.iter().enumerate() {
            if is_ventuno_big_core(idx as u32) {
                big_sum += load;
                big_count += 1;
            } else {
                little_sum += load;
                little_count += 1;
            }
        }
        (
            if big_count > 0 {
                big_sum / big_count as f32
            } else {
                0.0
            },
            if little_count > 0 {
                little_sum / little_count as f32
            } else {
                0.0
            },
        )
    } else {
        (0.0, 0.0)
    };

    let ((user_pct, system_pct, iowait_pct, idle_pct), cpu_total_ticks) =
        prof::time("cpu.stat", || {
            let cpu_stats = cpu_mem.cpu_stats().unwrap_or_else(get_cpu_stats);
            let mut lock = PREV_CPU_STATS.lock().unwrap_or_else(|e| e.into_inner());
            let pcts = compute_cpu_pct_from_stats(&cpu_stats, lock.as_ref());
            let window = lock
                .as_ref()
                .map(|prev| (prev.total_ticks(), cpu_stats.total_ticks()));
            *lock = Some(cpu_stats);
            (pcts, window)
        });

    let cpu = CpuSnapshot {
        total_load_pct: (total_load_pct * 10.0).round() / 10.0,
        big_cluster_load_pct: (big_cluster_load_pct * 10.0).round() / 10.0,
        little_cluster_load_pct: (little_cluster_load_pct * 10.0).round() / 10.0,
        per_core_pct,
        per_core_freq_mhz,
        clusters,
        user_pct,
        system_pct,
        iowait_pct,
        idle_pct,
    };

    let mem = cpu_mem.memory();
    let memory = MemorySnapshot {
        total_bytes: mem.total,
        used_bytes: mem.used(),
        available_bytes: mem.available,
        free_bytes: mem.free,
        swap_total_bytes: mem.swap_total,
        swap_used_bytes: mem.used_swap(),
        zram: prof::time("mem.zram", get_zram_info),
        transfers: Some(prof::time("mem.transfers", get_memory_transfer_metrics)),
    };

    let gpu = prof::time("gpu", get_adreno_gpu_metrics);
    let power_fan = prof::time("power_fan", get_hardware_power_fan);
    let thermals = prof::time("thermals", get_consolidated_thermals);
    let hexagon_npu = prof::time("npu", || {
        collect_hexagon_snapshot_with_inputs(
            power_fan.board_power_watts,
            Some(nsp_silicon_thermals_from_raw(&thermals.raw_zones)),
        )
    });
    let action_brain = prof::time("action_brain", collect_action_brain_snapshot);
    let storage = prof::time("storage", get_storage_snapshot);
    let network = prof::time("network", get_network_snapshot);
    let ai_diagnostics = prof::time("diagnostics", || {
        compute_ai_diagnostics(
            &cpu,
            &memory,
            &gpu,
            &hexagon_npu,
            &action_brain,
            &thermals,
            &power_fan,
            &storage,
            &network,
        )
    });

    let load_avg = System::load_average();
    let stats = StatsSnapshot {
        uptime_secs: System::uptime(),
        load_avg_1m: load_avg.one,
        load_avg_5m: load_avg.five,
        load_avg_15m: load_avg.fifteen,
    };

    // On Ventuno Q: Cores 0-3 are Big (A78C Gold/Prime), Cores 4-7 are Little (A55 Silver)
    let tracked_processes = if !tracked_patterns.is_empty() {
        Some(prof::time("proc.tracked", || {
            get_tracked_processes_with_predicate_opts(
                sys,
                tracked_patterns,
                is_ventuno_big_core,
                include_threads,
                cpu_total_ticks,
                cpu_mem.ncpus(),
            )
        }))
    } else {
        None
    };

    VentopSnapshot {
        timestamp_unix,
        timestamp_unix_ms,
        interval_ms: None,
        marker: None,
        run_facts: prof::time("run_facts", get_platform_run_facts),
        host,
        cpu,
        memory,
        gpu,
        hexagon_npu,
        action_brain,
        thermals,
        power_fan,
        storage,
        network,
        ai_diagnostics,
        stats,
        tracked_processes,
        events: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_snapshot_survives_poisoned_cpu_stats() {
        let root = crate::test_support::fixture_sysfs_root();
        let _guard = crate::file_cache::EnvGuard::set_root(root.path());
        crate::test_support::poison_mutex(&PREV_CPU_STATS);
        reset_prev_cpu_stats();
        let sampler = CpuMemSampler::default();
        let first = collect_snapshot_continuous(&System::new(), &sampler, &[], false);
        let second = collect_snapshot_continuous(&System::new(), &sampler, &[], false);
        assert!(!first.host.board.is_empty());
        assert!(!second.host.board.is_empty());
    }

    #[test]
    fn test_compute_cpu_pct_from_stats_sums_to_100() {
        reset_prev_cpu_stats();
        let t1 = CpuStats {
            user: 10000,
            nice: 500,
            system: 2000,
            idle: 80000,
            iowait: 100,
            irq: 50,
            softirq: 20,
            steal: 0,
        };
        let (u1, s1, io1, id1) = compute_cpu_pct_from_stats(&t1, None);
        let sum1 = u1 + s1 + io1 + id1;
        assert!(
            (sum1 - 100.0).abs() < 1e-4,
            "Initial tick must sum to 100.0%: {}",
            sum1
        );

        let t2 = CpuStats {
            user: 10600,
            nice: 500,
            system: 2300,
            idle: 80800,
            iowait: 150,
            irq: 90,
            softirq: 40,
            steal: 0,
        };
        let (u2, s2, io2, id2) = compute_cpu_pct_from_stats(&t2, Some(&t1));
        let sum2 = u2 + s2 + io2 + id2;
        assert!(
            (sum2 - 100.0).abs() < 1e-4,
            "Consecutive interval delta must sum to 100.0%: {}",
            sum2
        );

        assert!((u2 - 33.149).abs() < 0.01);
        assert!((s2 - 19.889).abs() < 0.01);
        assert!((io2 - 2.762).abs() < 0.01);
        assert!((id2 - 44.198).abs() < 0.01);

        let (u0, s0, io0, id0) = compute_cpu_pct_from_stats(&t2, Some(&t2));
        assert_eq!((u0, s0, io0, id0), (0.0, 0.0, 0.0, 100.0));
    }

    #[test]
    fn test_ventop_snapshot_serialization() {
        let sys = System::new();
        let snapshot = collect_snapshot_continuous(&sys, &CpuMemSampler::default(), &[], false);
        let json = serde_json::to_string(&snapshot).expect("should serialize");
        assert!(json.contains("Arduino Ventuno Q") || json.contains("Snapdragon"));
        assert!(json.contains("\"available_bytes\":"));
        assert!(json.contains("\"big_cluster_load_pct\":"));
        assert!(json.contains("\"little_cluster_load_pct\":"));
        assert!(json.contains("\"run_facts\":"));
        assert!(json.contains("\"events\":"));
        assert!(json.contains("\"storage\":"));
        assert!(json.contains("\"network\":"));
        assert!(json.contains("\"ai_diagnostics\":"));
        assert!(json.contains("\"power_idle_baseline_w\":"));
        assert!(json.contains("\"power_above_idle_w\":"));
        if snapshot.memory.zram.is_none() {
            assert!(!json.contains("\"zram\":null"));
        }
        if snapshot.gpu.duty_cycle_pct.is_none() {
            assert!(!json.contains("\"duty_cycle_pct\":null"));
        }
    }
}
