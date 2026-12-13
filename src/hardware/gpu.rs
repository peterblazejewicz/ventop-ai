// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use crate::file_cache::{read_cached_file, read_cached_u32, resolve_sysfs_path};
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

/// Qualcomm Adreno GPU telemetry
#[derive(Debug, Clone, serde::Serialize, Default)]
pub struct AdrenoGpuMetrics {
    pub cur_freq_mhz: Option<u32>,
    pub governor: Option<String>,
    pub available_frequencies_mhz: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duty_cycle_pct: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vram_used_mb: Option<u64>,
}

#[derive(Clone, Copy)]
struct PrevGpuEngineNs {
    engine_ns: u64,
    timestamp: Instant,
}

struct GpuClientPidCache {
    /// DRM client PIDs with the fd numbers that point at `/dev/dri/*`.
    clients: Vec<(u32, Vec<String>)>,
    known_non_drm_pids: std::collections::HashSet<u32>,
    last_scan: Instant,
    last_full_sweep: Instant,
}

static PREV_GPU_ENGINE: Mutex<Option<PrevGpuEngineNs>> = Mutex::new(None);
static GPU_CLIENT_PID_CACHE: Mutex<Option<GpuClientPidCache>> = Mutex::new(None);

/// Reset GPU engine delta tracker (useful for deterministic fixture tests)
pub fn reset_gpu_tracker() {
    if let Ok(mut guard) = PREV_GPU_ENGINE.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = GPU_CLIENT_PID_CACHE.lock() {
        *guard = None;
    }
}

/// List the fd numbers in a `/proc/<pid>/fd` directory that point at a DRM node.
fn list_drm_fds(fd_dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(fds) = fs::read_dir(fd_dir) {
        for fd_entry in fds.flatten() {
            if let Ok(target) = fs::read_link(fd_entry.path()) {
                let t_str = target.to_string_lossy();
                if t_str.starts_with("/dev/dri/card") || t_str.starts_with("/dev/dri/renderD") {
                    out.push(fd_entry.file_name().to_string_lossy().into_owned());
                }
            }
        }
    }
    out
}

/// Parse DRM `fdinfo` content (`drm-engine-gpu: <ns> ns`, `drm-total-memory: <val> KiB|MiB`)
pub fn parse_drm_fdinfo(content: &str) -> Option<(u64, u64)> {
    if !content.contains("drm-driver:") && !content.contains("drm-engine-gpu:") {
        return None;
    }
    let mut engine_ns = 0u64;
    let mut mem_bytes = 0u64;

    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("drm-engine-gpu:") {
            if let Some(num_str) = rest.split_whitespace().next() {
                engine_ns = num_str.parse::<u64>().unwrap_or(0);
            }
        } else if let Some(rest) = trimmed.strip_prefix("drm-total-memory:") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if let Some(val_str) = parts.first() {
                if let Ok(val) = val_str.parse::<u64>() {
                    let unit = parts.get(1).copied().unwrap_or("B");
                    mem_bytes = match unit {
                        "KiB" | "kB" => val * 1024,
                        "MiB" | "MB" => val * 1024 * 1024,
                        "GiB" | "GB" => val * 1024 * 1024 * 1024,
                        _ => val,
                    };
                }
            }
        }
    }

    Some((engine_ns, mem_bytes))
}

fn read_gpu_busy_and_vram(devfreq_base: &Path) -> (Option<f32>, Option<u64>) {
    let base_str = devfreq_base.to_string_lossy();

    // 1. Check direct sysfs GPU busy nodes (`gpu_busy_percentage` or `gpubusy`) if exposed
    if let Some(pct) = read_cached_u32(&format!("{}/gpu_busy_percentage", base_str))
        .or_else(|| read_cached_u32(&format!("{}/device/gpu_busy_percentage", base_str)))
    {
        return (Some(pct.min(100) as f32), None);
    }

    if let Ok(gpubusy_str) = read_cached_file(&format!("{}/device/gpubusy", base_str))
        .or_else(|_| read_cached_file(&format!("{}/gpubusy", base_str)))
    {
        let parts: Vec<&str> = gpubusy_str.split_whitespace().collect();
        if parts.len() >= 2 {
            if let (Ok(busy), Ok(total)) = (parts[0].parse::<u64>(), parts[1].parse::<u64>()) {
                if total > 0 {
                    let pct = (((busy as f64 / total as f64) * 100.0) * 10.0).round() / 10.0;
                    return (Some((pct as f32).clamp(0.0, 100.0)), None);
                }
            }
        }
    }

    // 2. Check debugfs DRI GEM memory (`/sys/kernel/debug/dri/0/mm`: `used <pages> pages`)
    let mut dri_vram_mb = None;
    if let Ok(mm_str) = read_cached_file("/sys/kernel/debug/dri/0/mm") {
        for line in mm_str.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("used ") {
                if let Some(pages_str) = rest.split_whitespace().next() {
                    if let Ok(pages) = pages_str.parse::<u64>() {
                        dri_vram_mb = Some((pages * 4096) / (1024 * 1024));
                        break;
                    }
                }
            }
        }
    }

    // 3. Inspect DRM client `/proc/<pid>/fdinfo/*` for `drm-engine-gpu` and `drm-total-memory`
    // Cache candidate DRM client PIDs for 2 seconds and remember non-DRM PIDs for 15 seconds.
    let now = Instant::now();
    let mut candidate_pids: Vec<(u32, Vec<String>)> = Vec::new();
    let mut known_non_drm_pids = std::collections::HashSet::new();
    let mut last_full_sweep = now;
    let mut use_cached = false;

    if let Ok(guard) = GPU_CLIENT_PID_CACHE.lock() {
        if let Some(ref cache) = *guard {
            if now.duration_since(cache.last_scan).as_millis() < 2000 {
                candidate_pids = cache.clients.clone();
                use_cached = true;
            } else if now.duration_since(cache.last_full_sweep).as_secs() < 15 {
                // Re-list the DRM fds of known clients (they open and close render fds);
                // a client with none left (or that exited) drops out until the next sweep.
                candidate_pids = cache
                    .clients
                    .iter()
                    .filter_map(|(pid, _)| {
                        let fds = list_drm_fds(&resolve_sysfs_path(format!("/proc/{}/fd", pid)));
                        (!fds.is_empty()).then_some((*pid, fds))
                    })
                    .collect();
                known_non_drm_pids = cache.known_non_drm_pids.clone();
                last_full_sweep = cache.last_full_sweep;
            }
        }
    }

    if !use_cached {
        let current_pid = std::process::id();
        let proc_dir = resolve_sysfs_path("/proc");
        if let Ok(entries) = fs::read_dir(&proc_dir) {
            for entry in entries.flatten() {
                if let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() {
                    if pid == current_pid
                        || candidate_pids.iter().any(|(p, _)| *p == pid)
                        || known_non_drm_pids.contains(&pid)
                    {
                        continue;
                    }
                    // Skip kernel worker threads (empty cmdline) when running against live /proc
                    if crate::file_cache::is_default_sysfs_root() {
                        let cmdline_path = entry.path().join("cmdline");
                        if fs::read(&cmdline_path)
                            .map(|b| b.is_empty())
                            .unwrap_or(true)
                        {
                            known_non_drm_pids.insert(pid);
                            continue;
                        }
                    }
                    let drm_fds = list_drm_fds(&entry.path().join("fd"));
                    if !drm_fds.is_empty() {
                        candidate_pids.push((pid, drm_fds));
                    } else {
                        known_non_drm_pids.insert(pid);
                    }
                }
            }
        }
        if let Ok(mut guard) = GPU_CLIENT_PID_CACHE.lock() {
            *guard = Some(GpuClientPidCache {
                clients: candidate_pids.clone(),
                known_non_drm_pids,
                last_scan: now,
                last_full_sweep,
            });
        }
    }

    let mut total_engine_ns = 0u64;
    let mut total_vram_bytes = 0u64;
    let mut found_drm = false;

    // Read fdinfo of the DRM fds only (gnome-shell holds about 120 fds, 10 of them DRM).
    for (pid, fds) in candidate_pids {
        let fdinfo_dir = resolve_sysfs_path(format!("/proc/{}/fdinfo", pid));
        {
            let mut max_pid_ns = 0u64;
            let mut max_pid_mem = 0u64;
            for fd in &fds {
                if let Ok(content) = fs::read_to_string(fdinfo_dir.join(fd)) {
                    if let Some((ns, mem)) = parse_drm_fdinfo(&content) {
                        found_drm = true;
                        max_pid_ns = max_pid_ns.max(ns);
                        max_pid_mem = max_pid_mem.max(mem);
                    }
                }
            }
            total_engine_ns = total_engine_ns.saturating_add(max_pid_ns);
            total_vram_bytes = total_vram_bytes.saturating_add(max_pid_mem);
        }
    }

    let fd_vram_mb = if total_vram_bytes > 0 {
        Some(total_vram_bytes / (1024 * 1024))
    } else {
        None
    };
    let vram_mb = dri_vram_mb.or(fd_vram_mb);

    let duty_pct = if found_drm {
        let mut guard = PREV_GPU_ENGINE.lock().unwrap_or_else(|e| e.into_inner());
        let res = if let Some(prev) = *guard {
            let elapsed_ns = now.duration_since(prev.timestamp).as_nanos() as u64;
            if elapsed_ns > 10_000_000 && total_engine_ns >= prev.engine_ns {
                let delta_ns = total_engine_ns - prev.engine_ns;
                let pct = (((delta_ns as f64 / elapsed_ns as f64) * 100.0) * 10.0).round() / 10.0;
                Some((pct as f32).clamp(0.0, 100.0))
            } else {
                Some(0.0)
            }
        } else {
            None
        };
        *guard = Some(PrevGpuEngineNs {
            engine_ns: total_engine_ns,
            timestamp: now,
        });
        res
    } else {
        None
    };

    (duty_pct, vram_mb)
}

fn discover_gpu_devfreq() -> Option<(std::path::PathBuf, Vec<u32>)> {
    let devfreq_dir = resolve_sysfs_path("/sys/class/devfreq");
    let mut gpu_devfreq_path = None;

    if let Ok(entries) = fs::read_dir(&devfreq_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let name_lower = name.to_lowercase();
            if name_lower.ends_with(".gpu")
                || name_lower.contains("gpu")
                || name_lower.contains("kgsl")
                || name_lower.contains("adreno")
            {
                gpu_devfreq_path = Some(entry.path());
                break;
            }
        }
    }

    let devfreq_base = gpu_devfreq_path?;
    let mut available_frequencies_mhz = Vec::new();
    if let Ok(content) = fs::read_to_string(devfreq_base.join("available_frequencies")) {
        for word in content.split_whitespace() {
            if let Ok(hz) = word.parse::<u64>() {
                available_frequencies_mhz.push((hz / 1_000_000) as u32);
            }
        }
        available_frequencies_mhz.sort_unstable();
    }
    Some((devfreq_base, available_frequencies_mhz))
}

/// Read Adreno GPU metrics dynamically from /sys/class/devfreq
pub fn get_adreno_gpu_metrics() -> AdrenoGpuMetrics {
    let discovered = if crate::file_cache::is_default_sysfs_root() {
        static GPU_DEVFREQ: std::sync::OnceLock<Option<(std::path::PathBuf, Vec<u32>)>> =
            std::sync::OnceLock::new();
        GPU_DEVFREQ.get_or_init(discover_gpu_devfreq).clone()
    } else {
        discover_gpu_devfreq()
    };

    let (devfreq_base, available_frequencies_mhz) = match discovered {
        Some(pair) => pair,
        None => {
            return AdrenoGpuMetrics {
                cur_freq_mhz: None,
                governor: None,
                available_frequencies_mhz: Vec::new(),
                duty_cycle_pct: None,
                vram_used_mb: None,
            };
        }
    };

    let base_str = devfreq_base.to_string_lossy();
    let cur_freq_mhz = read_cached_u32(&format!("{}/cur_freq", base_str)).map(|hz| hz / 1_000_000);

    let governor = read_cached_file(&format!("{}/governor", base_str))
        .ok()
        .map(|s| s.trim().to_string());

    let (duty_cycle_pct, vram_used_mb) = read_gpu_busy_and_vram(&devfreq_base);

    AdrenoGpuMetrics {
        cur_freq_mhz,
        governor,
        available_frequencies_mhz,
        duty_cycle_pct,
        vram_used_mb,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_cache::EnvGuard;

    #[test]
    fn test_dynamic_gpu_devfreq_discovery() {
        let temp_dir = std::env::temp_dir().join(format!("ventop_hw_gpu_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let gpu_node = temp_dir.join("sys/class/devfreq/kgsl-3d0.gpu");
        std::fs::create_dir_all(&gpu_node).unwrap();

        std::fs::write(gpu_node.join("cur_freq"), "623000000\n").unwrap();
        std::fs::write(gpu_node.join("governor"), "msm-adreno-tz\n").unwrap();
        std::fs::write(
            gpu_node.join("available_frequencies"),
            "315000000 623000000 877000000\n",
        )
        .unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        reset_gpu_tracker();
        let metrics = get_adreno_gpu_metrics();
        assert_eq!(metrics.cur_freq_mhz, Some(623));
        assert_eq!(metrics.governor.as_deref(), Some("msm-adreno-tz"));
        assert_eq!(metrics.available_frequencies_mhz, vec![315, 623, 877]);

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_dynamic_gpu_devfreq_missing() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_hw_gpu_missing_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        reset_gpu_tracker();
        let metrics = get_adreno_gpu_metrics();
        assert_eq!(metrics.cur_freq_mhz, None);
        assert_eq!(metrics.governor, None);
        assert!(metrics.available_frequencies_mhz.is_empty());

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_parse_drm_fdinfo_msm() {
        let sample = "\
pos:    0
flags:  02100002
mnt_id: 26
ino:    458
drm-driver:     msm
drm-client-id:  6
drm-engine-gpu: 9479881900 ns
drm-cycles-gpu: 8310978873
drm-maxfreq-gpu:        877000000 Hz
drm-total-memory:       52836 KiB
drm-shared-memory:      8 MiB
drm-active-memory:      0 B
drm-resident-memory:    52836 KiB
drm-purgeable-memory:   0 B
";
        let (ns, mem) = parse_drm_fdinfo(sample).expect("should parse msm fdinfo");
        assert_eq!(ns, 9_479_881_900);
        assert_eq!(mem, 52_836 * 1024);
    }
}
