// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use crate::file_cache::resolve_sysfs_path;
use crate::hardware::gpu::parse_drm_fdinfo_with_client;
use crate::hardware::is_big_core;
use crate::hexagon::inference::{
    parse_llm_args_from_cmdline, query_llama_slots, LlamaEngineMetrics,
};
#[cfg(unix)]
use crate::proc_scan::readlink_at_stack;
use crate::proc_scan::{
    contains_ascii_icase, get_or_run_unified_sweep, is_empty_cmdline, new_pid_walk_needed,
    newer_unified_sweep, read_last_pid, read_small_file_stack, PendingCheck, PendingPids,
};
use crate::sysinfo_ext::get_process_threads_placement_with_predicate_opts;
use std::collections::HashMap;
use std::fs;
#[cfg(unix)]
use std::fs::File;
use std::sync::Mutex;
use std::time::Instant;

/// Hexagon NPU / CDSP active process and model offload parameters
#[derive(Debug, Clone, serde::Serialize)]
pub struct FastRpcProcess {
    pub pid: u32,
    pub name: String,
    pub cmdline: String,
    pub model_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_size_mb: Option<u64>,
    pub target_device: String,     // e.g. "HTP0"
    pub n_threads: Option<u32>,    // -t 4
    pub n_gpu_layers: Option<u32>, // -ngl 99
    pub flash_attn: bool,          // -fa on
    pub context_size: Option<u32>, // -c 2048
    pub port: Option<u16>,         // --port 8000
    pub rss_mb: u64,
    pub device: String,
    pub devices: Vec<String>,
    pub polling_cpu_pct: f32,
    pub big_cores_cpu_pct: f32,
    pub little_cores_cpu_pct: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine_metrics: Option<LlamaEngineMetrics>,
}

struct ProcessCpuTracker {
    last_ticks: HashMap<u32, (u64, Instant)>,
}

static CPU_TRACKER: Mutex<Option<ProcessCpuTracker>> = Mutex::new(None);

struct FastRpcDiscoveryCache {
    last_scan: Instant,
    last_full_sweep: Instant,
    processes: Vec<FastRpcProcess>,
    known_non_client_pids: std::collections::HashSet<u32>,
    /// New pids that are not clients yet, re-inspected on every rescan before they are parked.
    pending: PendingPids,
    /// Last pid read just before the previous new-pid walk (`None` forces the next walk).
    walk_last_pid: Option<u32>,
}

static DISCOVERY_CACHE: Mutex<Option<FastRpcDiscoveryCache>> = Mutex::new(None);

/// Refresh dynamic per-process telemetry (RSS, CPU%, thread core split, and /slots) for an already-discovered process
fn refresh_fastrpc_process(mut proc: FastRpcProcess) -> Option<FastRpcProcess> {
    let proc_path = resolve_sysfs_path(format!("/proc/{}", proc.pid));
    let mut statm_buf = [0u8; 256];
    let statm_bytes = read_small_file_stack(&proc_path.join("statm"), &mut statm_buf)?;
    if let Ok(statm) = std::str::from_utf8(statm_bytes) {
        if let Some(pages_str) = statm.split_whitespace().nth(1) {
            if let Ok(pages) = pages_str.parse::<u64>() {
                proc.rss_mb = (pages * 4096) / (1024 * 1024);
            }
        }
    }

    proc.polling_cpu_pct = compute_process_cpu_pct(proc.pid);

    let (_, _, _, _, little_ticks, big_ticks) =
        get_process_threads_placement_with_predicate_opts(proc.pid, is_big_core, false);
    let total_ticks = little_ticks + big_ticks;
    let (big_ratio, little_ratio) = if total_ticks > 0 {
        (
            big_ticks as f32 / total_ticks as f32,
            little_ticks as f32 / total_ticks as f32,
        )
    } else {
        (1.0, 0.0)
    };
    proc.big_cores_cpu_pct = ((proc.polling_cpu_pct * big_ratio) * 10.0).round() / 10.0;
    proc.little_cores_cpu_pct = ((proc.polling_cpu_pct * little_ratio) * 10.0).round() / 10.0;
    proc.engine_metrics = proc.port.and_then(query_llama_slots);
    Some(proc)
}

/// Compute CPU usage percentage of a process (e.g. llama-server polling thread)
fn compute_process_cpu_pct(pid: u32) -> f32 {
    let stat_path = resolve_sysfs_path(format!("/proc/{}/stat", pid));
    let mut stat_buf = [0u8; 1024];
    if let Some(bytes) = read_small_file_stack(&stat_path, &mut stat_buf) {
        if let Ok(content) = std::str::from_utf8(bytes) {
            if let Some(after_comm) = content.rfind(')') {
                let rest = &content[after_comm + 1..];
                let mut fields = rest.split_whitespace();
                if let (Some(utime_s), Some(stime_s)) = (fields.nth(11), fields.next()) {
                    if let (Ok(utime), Ok(stime)) = (utime_s.parse::<u64>(), stime_s.parse::<u64>())
                    {
                        let total_ticks = utime + stime;
                        let now = Instant::now();

                        if let Ok(mut tracker_guard) = CPU_TRACKER.lock() {
                            if tracker_guard.is_none() {
                                *tracker_guard = Some(ProcessCpuTracker {
                                    last_ticks: HashMap::new(),
                                });
                            }
                            let tracker = tracker_guard.as_mut().unwrap();

                            let prev = tracker.last_ticks.insert(pid, (total_ticks, now));
                            if let Some((prev_ticks, prev_time)) = prev {
                                let elapsed_sec = now.duration_since(prev_time).as_secs_f32();
                                if elapsed_sec > 0.05 && total_ticks >= prev_ticks {
                                    let delta_ticks = total_ticks - prev_ticks;
                                    let cpu_pct = delta_ticks as f32 / elapsed_sec;
                                    return (cpu_pct * 10.0).round() / 10.0;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    0.0
}

fn build_fastrpc_process(
    pid: u32,
    name: String,
    cmdline: String,
    open_fastrpc_nodes: Vec<String>,
) -> FastRpcProcess {
    let mut rss_mb = 0;
    let statm_path = resolve_sysfs_path(format!("/proc/{}/statm", pid));
    let mut statm_buf = [0u8; 256];
    if let Some(bytes) = read_small_file_stack(&statm_path, &mut statm_buf) {
        if let Ok(statm) = std::str::from_utf8(bytes) {
            if let Some(pages_str) = statm.split_whitespace().nth(1) {
                if let Ok(pages) = pages_str.parse::<u64>() {
                    rss_mb = (pages * 4096) / (1024 * 1024);
                }
            }
        }
    }

    let (
        model_name,
        model_path,
        model_size_mb,
        target_device,
        n_threads,
        n_gpu_layers,
        flash_attn,
        context_size,
        port,
    ) = parse_llm_args_from_cmdline(&cmdline);

    let devices = if !open_fastrpc_nodes.is_empty() {
        open_fastrpc_nodes.clone()
    } else {
        vec!["/dev/fastrpc-cdsp".to_string()]
    };

    let device = if open_fastrpc_nodes
        .iter()
        .any(|d| d.ends_with("fastrpc-cdsp"))
    {
        "/dev/fastrpc-cdsp".to_string()
    } else if let Some(first) = open_fastrpc_nodes.first() {
        first.clone()
    } else {
        "/dev/fastrpc-cdsp".to_string()
    };

    let polling_cpu_pct = compute_process_cpu_pct(pid);

    let (_, _, _, _, little_ticks, big_ticks) =
        get_process_threads_placement_with_predicate_opts(pid, is_big_core, false);
    let total_ticks = little_ticks + big_ticks;
    let (big_ratio, little_ratio) = if total_ticks > 0 {
        (
            big_ticks as f32 / total_ticks as f32,
            little_ticks as f32 / total_ticks as f32,
        )
    } else {
        (1.0, 0.0)
    };
    let big_cores_cpu_pct = ((polling_cpu_pct * big_ratio) * 10.0).round() / 10.0;
    let little_cores_cpu_pct = ((polling_cpu_pct * little_ratio) * 10.0).round() / 10.0;
    let engine_metrics = port.and_then(query_llama_slots);

    FastRpcProcess {
        pid,
        name,
        cmdline,
        model_name,
        model_path,
        model_size_mb,
        target_device,
        n_threads,
        n_gpu_layers,
        flash_attn,
        context_size,
        port,
        rss_mb,
        device,
        devices,
        polling_cpu_pct,
        big_cores_cpu_pct,
        little_cores_cpu_pct,
        engine_metrics,
    }
}

/// Scan active AI workloads using a hybrid strategy:
/// 1. Command-line inspection (/proc/*/cmdline, world-readable) matching HTP / QNN / llama-server
/// 2. File descriptor inspection (/proc/*/fd, when elevated) matching /dev/fastrpc-cdsp*
pub fn scan_fastrpc_processes() -> Vec<FastRpcProcess> {
    let is_default_root = crate::file_cache::is_default_sysfs_root();
    let now = Instant::now();

    let mut found_map: HashMap<u32, FastRpcProcess> = HashMap::new();
    // A 15 s sweep that gpu ran since ours, adopted in place of our own next one.
    let mut adopted = None;

    if is_default_root {
        if let Ok(mut cache_guard) = DISCOVERY_CACHE.lock() {
            if let Some(ref mut cache) = *cache_guard {
                adopted = newer_unified_sweep(cache.last_full_sweep);
                if adopted.is_none() && cache.last_scan.elapsed().as_millis() < 1000 {
                    let refreshed: Vec<FastRpcProcess> = cache
                        .processes
                        .drain(..)
                        .filter_map(refresh_fastrpc_process)
                        .collect();
                    cache.processes = refreshed.clone();
                    return refreshed;
                }
                if adopted.is_none() && cache.last_full_sweep.elapsed().as_secs() < 15 {
                    let _s = edgetop_core::prof::section("npu.rescan");
                    let mut refreshed = Vec::with_capacity(cache.processes.len());
                    for p in cache.processes.drain(..) {
                        if let Some(rp) = refresh_fastrpc_process(p) {
                            found_map.insert(rp.pid, rp);
                        }
                    }
                    // Re-inspect pending pids on every rescan, not gated on the last pid: exec
                    // and the device open allocate no pid.
                    if !cache.pending.is_empty() {
                        let _p = edgetop_core::prof::section("npu.rescan.pending");
                        let known_non_client_pids = &mut cache.known_non_client_pids;
                        let clients = cache.pending.recheck(
                            now,
                            |pid| {
                                let pid_path = std::path::PathBuf::from(format!("/proc/{pid}"));
                                if !pid_path.exists() {
                                    return PendingCheck::Gone;
                                }
                                match inspect_single_fastrpc_pid(pid, &pid_path) {
                                    Some(proc) => PendingCheck::Client(proc),
                                    None => PendingCheck::NotYet,
                                }
                            },
                            |pid| {
                                known_non_client_pids.insert(pid);
                            },
                        );
                        found_map.extend(clients);
                    }
                    // New pids are found only by walking /proc. Skip the walk while the last
                    // allocated pid is unchanged; the value is read before the walk so that a
                    // fork during the walk triggers the next one.
                    let last_pid = read_last_pid();
                    if new_pid_walk_needed(last_pid, cache.walk_last_pid) {
                        cache.walk_last_pid = last_pid;
                        let walk_section = edgetop_core::prof::section("npu.rescan.walk");
                        let current_pid = std::process::id();
                        let mut walk_complete = false;
                        if let Ok(entries) = fs::read_dir("/proc") {
                            walk_complete = true;
                            for entry in entries {
                                let Ok(entry) = entry else {
                                    walk_complete = false;
                                    continue;
                                };
                                let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>()
                                else {
                                    continue;
                                };
                                if pid == current_pid
                                    || found_map.contains_key(&pid)
                                    || cache.known_non_client_pids.contains(&pid)
                                    || cache.pending.contains(pid)
                                {
                                    continue;
                                }
                                match inspect_single_fastrpc_pid(pid, &entry.path()) {
                                    Some(proc) => {
                                        found_map.insert(pid, proc);
                                    }
                                    // Not a client at first sight: pending, parked later.
                                    None => {
                                        if cache.pending.defer(pid, now) {
                                            cache.known_non_client_pids.insert(pid);
                                        }
                                    }
                                }
                            }
                        }
                        drop(walk_section);
                        // A walk that did not complete must not gate the next one.
                        if !walk_complete {
                            cache.walk_last_pid = None;
                        }
                    }
                    refreshed.extend(found_map.into_values());
                    refreshed.sort_by_key(|p| std::cmp::Reverse(p.rss_mb));
                    if let Ok(mut tracker_guard) = CPU_TRACKER.lock() {
                        if let Some(tracker) = tracker_guard.as_mut() {
                            tracker
                                .last_ticks
                                .retain(|pid, _| refreshed.iter().any(|p| p.pid == *pid));
                        }
                    }
                    cache.processes = refreshed.clone();
                    cache.last_scan = now;
                    return refreshed;
                }
            }
        }
    }

    if is_default_root {
        // An adopted sweep is at most ~1 tick old; the 1 s refresh TTL counts from the sweep.
        let is_adopted = adopted.is_some();
        let _adopt_section = is_adopted.then(|| edgetop_core::prof::section("npu.sweep_adopt"));
        let (sweep, last_pid) = adopted
            .unwrap_or_else(|| get_or_run_unified_sweep(false, parse_drm_fdinfo_with_client));
        let last_scan = if is_adopted { sweep.timestamp } else { now };
        for cand in sweep.fastrpc_candidates {
            let proc =
                build_fastrpc_process(cand.pid, cand.name, cand.cmdline, cand.open_fastrpc_nodes);
            found_map.insert(cand.pid, proc);
        }
        if let Ok(mut tracker_guard) = CPU_TRACKER.lock() {
            if let Some(tracker) = tracker_guard.as_mut() {
                tracker
                    .last_ticks
                    .retain(|pid, _| found_map.contains_key(pid));
            }
        }
        let mut processes: Vec<FastRpcProcess> = found_map.into_values().collect();
        processes.sort_by_key(|p| std::cmp::Reverse(p.rss_mb));
        if let Ok(mut cache_guard) = DISCOVERY_CACHE.lock() {
            let mut known_non_client_pids = sweep.non_fastrpc_pids;
            let mut pending = PendingPids::default();
            // Non-client pids new since the previous cache go pending, not parked. On the
            // first sweep there is no previous cache and all are parked.
            if let Some(old) = cache_guard.take() {
                pending = old.pending;
                pending.after_sweep(
                    &mut known_non_client_pids,
                    |pid| {
                        old.known_non_client_pids.contains(&pid)
                            || old.processes.iter().any(|p| p.pid == pid)
                    },
                    now,
                );
            }
            *cache_guard = Some(FastRpcDiscoveryCache {
                last_scan,
                last_full_sweep: sweep.timestamp,
                processes: processes.clone(),
                known_non_client_pids,
                pending,
                // The sweep's pre-walk last pid: the first rescan walks only if it changed.
                walk_last_pid: last_pid,
            });
        }
        return processes;
    }

    let current_pid = std::process::id();
    let proc_dir = resolve_sysfs_path("/proc");
    let entries = match fs::read_dir(&proc_dir) {
        Ok(e) => e,
        Err(_) => return Vec::new(),
    };

    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();
        let pid: u32 = match name_str.parse() {
            Ok(p) => p,
            Err(_) => continue,
        };
        if pid == current_pid || found_map.contains_key(&pid) {
            continue;
        }
        if let Some(proc) = inspect_single_fastrpc_pid(pid, &entry.path()) {
            found_map.insert(pid, proc);
        }
    }

    if let Ok(mut tracker_guard) = CPU_TRACKER.lock() {
        if let Some(tracker) = tracker_guard.as_mut() {
            tracker
                .last_ticks
                .retain(|pid, _| found_map.contains_key(pid));
        }
    }

    let mut processes: Vec<FastRpcProcess> = found_map.into_values().collect();
    processes.sort_by_key(|p| std::cmp::Reverse(p.rss_mb));
    processes
}

/// Inspect one pid: `Some` if it is a FastRPC client now. `None` covers an empty or unreadable
/// cmdline, a shell, a FastRPC daemon, and (fds readable) no `/dev/fastrpc-cdsp*` open yet.
fn inspect_single_fastrpc_pid(pid: u32, pid_path: &std::path::Path) -> Option<FastRpcProcess> {
    if is_empty_cmdline(&pid_path.join("cmdline")) {
        return None;
    }

    let cmdline = fs::read(pid_path.join("cmdline"))
        .map(|bytes| {
            bytes
                .split(|&b| b == 0)
                .map(|s| String::from_utf8_lossy(s))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();

    if cmdline.is_empty() {
        return None;
    }

    let name = fs::read_to_string(pid_path.join("comm"))
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    let name_lower = name.to_lowercase();

    if name_lower == "bash"
        || name_lower == "sh"
        || name_lower == "dash"
        || name_lower == "zsh"
        || name_lower.ends_with(".sh")
        || name_lower.ends_with(".s")
    {
        return None;
    }

    const DAEMON_BLACKLIST: &[&[u8]] = &[
        b"cdsprpcd",
        b"adsprpcd",
        b"fastrpc-daemon",
        b"qrtr-lookup",
        b"sensors-daemon",
        b"pulseaudio",
        b"pipewire",
        b"audio-hal",
    ];
    let first_cmd_word = cmdline.split_whitespace().next().unwrap_or("").as_bytes();
    let name_bytes = name.as_bytes();
    let cmd_bytes = cmdline.as_bytes();
    let is_daemon = DAEMON_BLACKLIST.iter().any(|d| {
        contains_ascii_icase(name_bytes, d)
            || contains_ascii_icase(first_cmd_word, d)
            || cmd_bytes
                .windows(d.len() + 1)
                .any(|w| w[0] == b'/' && w[1..].eq_ignore_ascii_case(d))
    });
    if is_daemon {
        return None;
    }

    let is_npu_binary =
        name_lower.contains("llama") || name_lower.contains("qnn") || name_lower.contains("snpe");
    let has_explicit_htp = cmdline.contains("-dev HTP")
        || cmdline.contains("--device HTP")
        || cmdline.contains("HTP0")
        || cmdline.contains("libggml-hexagon")
        || name_lower.contains("qnn")
        || name_lower.contains("snpe");
    let is_cpu_only_flags = cmdline.contains("--embedding")
        || cmdline.contains("-ngl 0")
        || cmdline.contains("--n-gpu-layers 0");
    let is_npu_cmdline = is_npu_binary
        && (has_explicit_htp
            || (!is_cpu_only_flags && (cmdline.contains("-m") || cmdline.contains("--model"))));

    let mut open_fastrpc_nodes = Vec::new();
    let fd_dir = pid_path.join("fd");
    let mut fd_read_success = false;

    #[cfg(unix)]
    if let Ok(fd_dir_file) = File::open(&fd_dir) {
        if let Ok(fd_entries) = fs::read_dir(&fd_dir) {
            use std::os::unix::ffi::OsStrExt;
            use std::os::unix::io::AsRawFd;
            fd_read_success = true;
            let dir_fd = fd_dir_file.as_raw_fd();
            let mut link_buf = [0u8; 128];
            for fd_entry in fd_entries.flatten() {
                if let Some(target_bytes) =
                    readlink_at_stack(dir_fd, fd_entry.file_name().as_bytes(), &mut link_buf)
                {
                    let is_cdsp_dev = target_bytes == b"/dev/fastrpc-cdsp"
                        || target_bytes == b"/dev/fastrpc-cdsp-secure"
                        || target_bytes.ends_with(b"/fastrpc-cdsp")
                        || target_bytes.ends_with(b"/fastrpc-cdsp-secure");
                    if is_cdsp_dev {
                        let node = String::from_utf8_lossy(target_bytes).into_owned();
                        if !open_fastrpc_nodes.contains(&node) {
                            open_fastrpc_nodes.push(node);
                        }
                    }
                }
            }
        }
    }
    #[cfg(not(unix))]
    if let Ok(fd_entries) = fs::read_dir(&fd_dir) {
        fd_read_success = true;
        for fd_entry in fd_entries.flatten() {
            if let Ok(target) = fs::read_link(fd_entry.path()) {
                let target_str = target.to_string_lossy();
                let is_cdsp_dev = target_str == "/dev/fastrpc-cdsp"
                    || target_str == "/dev/fastrpc-cdsp-secure"
                    || target_str.ends_with("/fastrpc-cdsp")
                    || target_str.ends_with("/fastrpc-cdsp-secure");
                if is_cdsp_dev {
                    let node = target_str.to_string();
                    if !open_fastrpc_nodes.contains(&node) {
                        open_fastrpc_nodes.push(node);
                    }
                }
            }
        }
    }

    let is_qualified = if fd_read_success {
        !open_fastrpc_nodes.is_empty()
    } else {
        is_npu_cmdline
    };

    if !is_qualified {
        return None;
    }

    Some(build_fastrpc_process(
        pid,
        name,
        cmdline,
        open_fastrpc_nodes,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_cache::EnvGuard;

    #[test]
    fn test_scan_fastrpc_processes_filters_daemons_and_adsp() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_proc_scan_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);

        // 1. PID 101: cdsprpcd (Qualcomm Compute DSP daemon) opening /dev/fastrpc-cdsp
        let p101 = temp_dir.join("proc/101");
        std::fs::create_dir_all(p101.join("fd")).unwrap();
        std::fs::write(p101.join("comm"), "cdsprpcd\n").unwrap();
        std::fs::write(p101.join("cmdline"), "/usr/sbin/cdsprpcd\0").unwrap();
        std::fs::write(p101.join("statm"), "0 3500 0\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/dev/fastrpc-cdsp", p101.join("fd/0")).unwrap();
        #[cfg(not(unix))]
        std::fs::write(p101.join("fd/0"), "/dev/fastrpc-cdsp").unwrap();

        // 2. PID 102: adsprpcd (Audio DSP daemon) opening /dev/fastrpc-adsp
        let p102 = temp_dir.join("proc/102");
        std::fs::create_dir_all(p102.join("fd")).unwrap();
        std::fs::write(p102.join("comm"), "adsprpcd\n").unwrap();
        std::fs::write(p102.join("cmdline"), "/usr/sbin/adsprpcd\0").unwrap();
        std::fs::write(p102.join("statm"), "0 2500 0\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/dev/fastrpc-adsp", p102.join("fd/0")).unwrap();
        #[cfg(not(unix))]
        std::fs::write(p102.join("fd/0"), "/dev/fastrpc-adsp").unwrap();

        // 3. PID 103: fastrpc-daemon opening /dev/fastrpc-cdsp
        let p103 = temp_dir.join("proc/103");
        std::fs::create_dir_all(p103.join("fd")).unwrap();
        std::fs::write(p103.join("comm"), "fastrpc-daemon\n").unwrap();
        std::fs::write(p103.join("cmdline"), "/usr/bin/fastrpc-daemon\0").unwrap();
        std::fs::write(p103.join("statm"), "0 1000 0\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/dev/fastrpc-cdsp", p103.join("fd/0")).unwrap();
        #[cfg(not(unix))]
        std::fs::write(p103.join("fd/0"), "/dev/fastrpc-cdsp").unwrap();

        // 4. PID 104: pulseaudio audio client opening /dev/fastrpc-adsp
        let p104 = temp_dir.join("proc/104");
        std::fs::create_dir_all(p104.join("fd")).unwrap();
        std::fs::write(p104.join("comm"), "pulseaudio\n").unwrap();
        std::fs::write(p104.join("cmdline"), "/usr/bin/pulseaudio\0").unwrap();
        std::fs::write(p104.join("statm"), "0 8000 0\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/dev/fastrpc-adsp", p104.join("fd/0")).unwrap();
        #[cfg(not(unix))]
        std::fs::write(p104.join("fd/0"), "/dev/fastrpc-adsp").unwrap();

        // 5. PID 105: genuine llama-server process opening /dev/fastrpc-cdsp
        let p105 = temp_dir.join("proc/105");
        std::fs::create_dir_all(p105.join("fd")).unwrap();
        std::fs::write(p105.join("comm"), "llama-server\n").unwrap();
        let cmd = [
            "/opt/bin/llama-server",
            "-m",
            "/models/qwen.gguf",
            "-dev",
            "HTP0",
            "-t",
            "4",
        ]
        .join("\0");
        std::fs::write(p105.join("cmdline"), cmd).unwrap();
        std::fs::write(p105.join("statm"), "0 716800 0\n").unwrap(); // 716800 pages * 4KB = 2800 MB
        #[cfg(unix)]
        std::os::unix::fs::symlink("/dev/fastrpc-cdsp", p105.join("fd/0")).unwrap();
        #[cfg(not(unix))]
        std::fs::write(p105.join("fd/0"), "/dev/fastrpc-cdsp").unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        let procs = scan_fastrpc_processes();

        // ONLY PID 105 must be admitted; daemons and ADSP clients must be filtered out!
        assert_eq!(
            procs.len(),
            1,
            "Only genuine llama-server process should be admitted"
        );
        assert_eq!(procs[0].pid, 105);
        assert_eq!(procs[0].name, "llama-server");
        assert_eq!(procs[0].model_name, Some("qwen.gguf".to_string()));
        assert_eq!(procs[0].rss_mb, 2800);

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
