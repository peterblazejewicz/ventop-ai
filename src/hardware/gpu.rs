// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use crate::file_cache::{read_cached_file, read_cached_u32, resolve_sysfs_path};
#[cfg(not(unix))]
use crate::proc_scan::read_small_file_stack;
use crate::proc_scan::{
    filter_and_dedup_drm_fds, get_or_run_unified_sweep, is_empty_cmdline, new_pid_walk_needed,
    newer_unified_sweep, read_last_pid, reset_unified_proc_sweep, PendingCheck, PendingPids,
};
#[cfg(unix)]
use crate::proc_scan::{read_file_at_stack, readlink_at_stack};
use std::fs;
#[cfg(unix)]
use std::fs::File;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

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
    /// New pids that are not DRM clients yet, re-inspected on every rescan before they are parked.
    pending: PendingPids,
    last_scan: Instant,
    last_full_sweep: Instant,
    /// Last pid read just before the previous new-pid walk (`None` forces the next walk).
    walk_last_pid: Option<u32>,
}

/// A DRM client whose fdinfo values (`drm-engine-gpu`, `drm-total-memory`) stayed the same for this
/// many reads in a row, and for at least `IDLE_CLIENT_POLL` since the first read with these
/// values, is idle: it is read only every `IDLE_CLIENT_POLL`, and any change returns it to a read
/// on every call. Its busy and memory may so lag up to `IDLE_CLIENT_POLL` + 1 tick. The time
/// condition keeps short ticks (200 ms) from taking a client that paused for 0.4 s as idle.
const IDLE_CLIENT_READS: u8 = 3;
/// 2 s less a margin for tick jitter, so that a 1 s tick reads an idle client every 2nd tick.
const IDLE_CLIENT_POLL: Duration = Duration::from_millis(1900);

/// The last fdinfo read of one DRM client pid.
struct ClientRead {
    pid: u32,
    fds: Vec<String>,
    engine_ns: u64,
    mem_bytes: u64,
    /// Reads in a row with the same values, this one included.
    same_reads: u8,
    /// Time of the first read with the current values.
    same_since: Instant,
    read_at: Instant,
}

impl ClientRead {
    /// Whether the client is idle at `now`: the same values for `IDLE_CLIENT_READS` reads and for
    /// at least `IDLE_CLIENT_POLL` since the first of them.
    fn is_idle(&self, now: Instant) -> bool {
        self.same_reads >= IDLE_CLIENT_READS
            && now.duration_since(self.same_since) >= IDLE_CLIENT_POLL
    }

    /// Whether the client must be read now: its fds changed, it is not idle, or its poll is due.
    fn is_due(&self, fds: &[String], now: Instant) -> bool {
        self.fds != fds
            || !self.is_idle(now)
            || now.duration_since(self.read_at) >= IDLE_CLIENT_POLL
    }

    /// The record after a read that returned `engine_ns` and `mem_bytes`.
    fn after_read(
        prev: Option<&ClientRead>,
        pid: u32,
        fds: Vec<String>,
        engine_ns: u64,
        mem_bytes: u64,
        now: Instant,
    ) -> ClientRead {
        let (same_reads, same_since) = match prev {
            Some(p) if p.fds == fds && p.engine_ns == engine_ns && p.mem_bytes == mem_bytes => {
                (p.same_reads.saturating_add(1), p.same_since)
            }
            _ => (1, now),
        };
        ClientRead {
            pid,
            fds,
            engine_ns,
            mem_bytes,
            same_reads,
            same_since,
            read_at: now,
        }
    }
}

/// Engine time of a client read again after skipped polls that belongs before the previous call:
/// the delta since its last read is spread evenly over that interval, so that busy shows the
/// client's mean rate (late) and not the skipped calls' work in one call.
fn engine_ns_before_prev_call(
    delta_ns: u64,
    last_read: Instant,
    prev_call: Instant,
    now: Instant,
) -> u64 {
    if last_read >= prev_call {
        return 0;
    }
    let span = now.duration_since(last_read).as_nanos();
    let before = prev_call.duration_since(last_read).as_nanos();
    (delta_ns as u128 * before / span) as u64
}

static PREV_GPU_ENGINE: Mutex<Option<PrevGpuEngineNs>> = Mutex::new(None);
static GPU_CLIENT_PID_CACHE: Mutex<Option<GpuClientPidCache>> = Mutex::new(None);
/// Last fdinfo read per DRM client (only for the default root; fixture roots read every call).
static GPU_CLIENT_READS: Mutex<Vec<ClientRead>> = Mutex::new(Vec::new());

/// Reset GPU engine delta tracker (useful for deterministic fixture tests)
pub fn reset_gpu_tracker() {
    if let Ok(mut guard) = PREV_GPU_ENGINE.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = GPU_CLIENT_PID_CACHE.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = GPU_CLIENT_READS.lock() {
        guard.clear();
    }
    reset_unified_proc_sweep();
}

/// List the fd numbers in a `/proc/<pid>/fd` directory that point at a DRM node,
/// filtered to nodes exposing DRM fdinfo metrics and deduplicated by `(device_target, drm-client-id)`.
fn list_drm_fds(fd_dir: &std::path::Path) -> Vec<String> {
    let mut raw: Vec<(String, String)> = Vec::new();
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::io::AsRawFd;
        if let Ok(dir_file) = File::open(fd_dir) {
            if let Ok(fds) = fs::read_dir(fd_dir) {
                let dir_fd = dir_file.as_raw_fd();
                let mut link_buf = [0u8; 128];
                for fd_entry in fds.flatten() {
                    let fname = fd_entry.file_name();
                    let fname_bytes = fname.as_bytes();
                    if let Some(target_bytes) =
                        readlink_at_stack(dir_fd, fname_bytes, &mut link_buf)
                    {
                        if target_bytes.starts_with(b"/dev/dri/card")
                            || target_bytes.starts_with(b"/dev/dri/renderD")
                        {
                            if let (Ok(fd_s), Ok(tgt_s)) = (
                                std::str::from_utf8(fname_bytes),
                                std::str::from_utf8(target_bytes),
                            ) {
                                raw.push((fd_s.to_string(), tgt_s.to_string()));
                            }
                        }
                    }
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        if let Ok(fds) = fs::read_dir(fd_dir) {
            for fd_entry in fds.flatten() {
                if let Ok(target) = fs::read_link(fd_entry.path()) {
                    let t_str = target.to_string_lossy();
                    if t_str.starts_with("/dev/dri/card") || t_str.starts_with("/dev/dri/renderD") {
                        raw.push((
                            fd_entry.file_name().to_string_lossy().into_owned(),
                            t_str.to_string(),
                        ));
                    }
                }
            }
        }
    }
    if raw.is_empty() {
        return Vec::new();
    }
    if let Some(pid_dir) = fd_dir.parent() {
        let fdinfo_dir = pid_dir.join("fdinfo");
        if fdinfo_dir.exists() {
            return filter_and_dedup_drm_fds(&fdinfo_dir, raw, &parse_drm_fdinfo_with_client);
        }
    }
    raw.into_iter().map(|(fd, _)| fd).collect()
}

/// Parse DRM `fdinfo` content (`drm-client-id:`, `drm-engine-gpu: <ns> ns`, `drm-total-memory: <val> KiB|MiB`)
pub fn parse_drm_fdinfo_with_client(content: &str) -> Option<(Option<u64>, u64, u64)> {
    if !content.contains("drm-driver:") && !content.contains("drm-engine-gpu:") {
        return None;
    }
    let mut client_id = None;
    let mut engine_ns = 0u64;
    let mut mem_bytes = 0u64;

    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("drm-client-id:") {
            client_id = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<u64>().ok());
        } else if let Some(rest) = trimmed.strip_prefix("drm-engine-gpu:") {
            if let Some(num_str) = rest.split_whitespace().next() {
                engine_ns = num_str.parse::<u64>().unwrap_or(0);
            }
        } else if let Some(rest) = trimmed.strip_prefix("drm-total-memory:") {
            let mut parts = rest.split_whitespace();
            if let Some(val_str) = parts.next() {
                if let Ok(val) = val_str.parse::<u64>() {
                    let unit = parts.next().unwrap_or("B");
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

    Some((client_id, engine_ns, mem_bytes))
}

/// Parse DRM `fdinfo` content (`drm-engine-gpu: <ns> ns`, `drm-total-memory: <val> KiB|MiB`)
pub fn parse_drm_fdinfo(content: &str) -> Option<(u64, u64)> {
    let (_, engine_ns, mem_bytes) = parse_drm_fdinfo_with_client(content)?;
    Some((engine_ns, mem_bytes))
}

enum GpuBusySource {
    DirectPct(String),
    DirectRatio(String),
    DrmFdinfo,
}

fn discover_gpu_busy_source(base_str: &str) -> GpuBusySource {
    for suffix in ["gpu_busy_percentage", "device/gpu_busy_percentage"] {
        let p = format!("{}/{}", base_str, suffix);
        if read_cached_u32(&p).is_some() {
            return GpuBusySource::DirectPct(p);
        }
    }
    for suffix in ["device/gpubusy", "gpubusy"] {
        let p = format!("{}/{}", base_str, suffix);
        if read_cached_file(&p).is_ok() {
            return GpuBusySource::DirectRatio(p);
        }
    }
    GpuBusySource::DrmFdinfo
}

fn read_gpu_busy_and_vram(devfreq_base: &Path) -> (Option<f32>, Option<u64>) {
    let base_str = devfreq_base.to_string_lossy();

    // 1. Check direct sysfs GPU busy nodes (`gpu_busy_percentage` or `gpubusy`) if exposed
    let owned_source;
    let busy_source = if crate::file_cache::is_default_sysfs_root() {
        static GPU_BUSY_SOURCE: std::sync::OnceLock<GpuBusySource> = std::sync::OnceLock::new();
        GPU_BUSY_SOURCE.get_or_init(|| discover_gpu_busy_source(&base_str))
    } else {
        owned_source = discover_gpu_busy_source(&base_str);
        &owned_source
    };

    match busy_source {
        GpuBusySource::DirectPct(p) => {
            if let Some(pct) = read_cached_u32(p) {
                return (Some(pct.min(100) as f32), None);
            }
        }
        GpuBusySource::DirectRatio(p) => {
            if let Ok(gpubusy_str) = read_cached_file(p) {
                let mut parts = gpubusy_str.split_whitespace();
                if let (Some(p0), Some(p1)) = (parts.next(), parts.next()) {
                    if let (Ok(busy), Ok(total)) = (p0.parse::<u64>(), p1.parse::<u64>()) {
                        if total > 0 {
                            let pct =
                                (((busy as f64 / total as f64) * 100.0) * 10.0).round() / 10.0;
                            return (Some((pct as f32).clamp(0.0, 100.0)), None);
                        }
                    }
                }
            }
        }
        GpuBusySource::DrmFdinfo => {}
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
    let is_default_root = crate::file_cache::is_default_sysfs_root();
    let mut candidate_pids: Vec<(u32, Vec<String>)> = Vec::new();
    let mut use_cached = false;
    let mut needs_full_sweep = true;

    if is_default_root {
        if let Ok(mut guard) = GPU_CLIENT_PID_CACHE.lock() {
            if let Some(ref mut cache) = *guard {
                if let Some((sweep, last_pid)) = newer_unified_sweep(cache.last_full_sweep) {
                    // fastrpc ran the 15 s sweep since ours: adopt it instead of running our own
                    // later, so that both consumers share one sweep. It is at most ~1 tick old,
                    // and the 2 s client TTL counts from the sweep.
                    let _s = edgetop_core::prof::section("gpu.sweep_adopt");
                    let mut known_non_drm_pids = sweep.non_drm_pids;
                    let old_known = std::mem::take(&mut cache.known_non_drm_pids);
                    let old_clients = &cache.clients;
                    cache.pending.after_sweep(
                        &mut known_non_drm_pids,
                        |pid| {
                            old_known.contains(&pid) || old_clients.iter().any(|(p, _)| *p == pid)
                        },
                        now,
                    );
                    cache.clients = sweep.drm_clients;
                    cache.known_non_drm_pids = known_non_drm_pids;
                    cache.last_scan = sweep.timestamp;
                    cache.last_full_sweep = sweep.timestamp;
                    cache.walk_last_pid = last_pid;
                    candidate_pids = cache.clients.clone();
                    use_cached = true;
                } else if now.duration_since(cache.last_scan).as_millis() < 2000 {
                    candidate_pids = cache.clients.clone();
                    use_cached = true;
                } else if now.duration_since(cache.last_full_sweep).as_secs() < 15 {
                    let _s = edgetop_core::prof::section("gpu.rescan");
                    needs_full_sweep = false;
                    // Re-list the DRM fds of known clients (they open and close render fds);
                    // a client with none left (or that exited) drops out until the next walk.
                    let relist_section = edgetop_core::prof::section("gpu.rescan.relist");
                    cache.clients.retain_mut(|(pid, fds)| {
                        let new_fds =
                            list_drm_fds(&resolve_sysfs_path(format!("/proc/{}/fd", pid)));
                        if new_fds.is_empty() {
                            false
                        } else {
                            *fds = new_fds;
                            true
                        }
                    });
                    drop(relist_section);
                    // Re-inspect pending pids on every rescan, not gated on the last pid: exec
                    // and the device open allocate no pid.
                    if !cache.pending.is_empty() {
                        let _p = edgetop_core::prof::section("gpu.rescan.pending");
                        let known_non_drm_pids = &mut cache.known_non_drm_pids;
                        let clients = cache.pending.recheck(
                            now,
                            |pid| {
                                let pid_path = std::path::PathBuf::from(format!("/proc/{pid}"));
                                if !pid_path.exists() {
                                    return PendingCheck::Gone;
                                }
                                if is_empty_cmdline(&pid_path.join("cmdline")) {
                                    return PendingCheck::NotYet;
                                }
                                let drm_fds = list_drm_fds(&pid_path.join("fd"));
                                if drm_fds.is_empty() {
                                    PendingCheck::NotYet
                                } else {
                                    PendingCheck::Client(drm_fds)
                                }
                            },
                            |pid| {
                                known_non_drm_pids.insert(pid);
                            },
                        );
                        cache.clients.extend(clients);
                    }
                    // New pids are found only by walking /proc. Skip the walk while the last
                    // allocated pid is unchanged; the value is read before the walk so that a
                    // fork during the walk triggers the next one.
                    let last_pid = read_last_pid();
                    if new_pid_walk_needed(last_pid, cache.walk_last_pid) {
                        cache.walk_last_pid = last_pid;
                        let walk_section = edgetop_core::prof::section("gpu.rescan.walk");
                        let current_pid = std::process::id();
                        let mut walk_complete = false;
                        if let Ok(entries) = fs::read_dir("/proc") {
                            walk_complete = true;
                            for entry in entries {
                                let Ok(entry) = entry else {
                                    walk_complete = false;
                                    continue;
                                };
                                if let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>()
                                {
                                    if pid == current_pid
                                        || cache.clients.iter().any(|(p, _)| *p == pid)
                                        || cache.known_non_drm_pids.contains(&pid)
                                        || cache.pending.contains(pid)
                                    {
                                        continue;
                                    }
                                    let drm_fds = if is_empty_cmdline(&entry.path().join("cmdline"))
                                    {
                                        Vec::new()
                                    } else {
                                        list_drm_fds(&entry.path().join("fd"))
                                    };
                                    if !drm_fds.is_empty() {
                                        cache.clients.push((pid, drm_fds));
                                    } else if cache.pending.defer(pid, now) {
                                        // Not a client at first sight: pending, parked later;
                                        // parked at once only when the pending map is full.
                                        cache.known_non_drm_pids.insert(pid);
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
                    cache.last_scan = now;
                    candidate_pids = cache.clients.clone();
                    use_cached = true;
                }
            }
        }
    }

    if !use_cached {
        if is_default_root && needs_full_sweep {
            let (sweep, last_pid) = get_or_run_unified_sweep(false, parse_drm_fdinfo_with_client);
            candidate_pids = sweep.drm_clients;
            if let Ok(mut guard) = GPU_CLIENT_PID_CACHE.lock() {
                let mut known_non_drm_pids = sweep.non_drm_pids;
                let mut pending = PendingPids::default();
                // Non-client pids new since the previous cache go pending, not parked. On the
                // first sweep there is no previous cache and all are parked.
                if let Some(old) = guard.take() {
                    pending = old.pending;
                    pending.after_sweep(
                        &mut known_non_drm_pids,
                        |pid| {
                            old.known_non_drm_pids.contains(&pid)
                                || old.clients.iter().any(|(p, _)| *p == pid)
                        },
                        now,
                    );
                }
                *guard = Some(GpuClientPidCache {
                    clients: candidate_pids.clone(),
                    known_non_drm_pids,
                    pending,
                    last_scan: now,
                    last_full_sweep: sweep.timestamp,
                    // The sweep's pre-walk last pid: the first rescan walks only if it changed.
                    walk_last_pid: last_pid,
                });
            }
        } else {
            let current_pid = std::process::id();
            let proc_dir = resolve_sysfs_path("/proc");
            if let Ok(entries) = fs::read_dir(&proc_dir) {
                for entry in entries.flatten() {
                    if let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() {
                        if pid == current_pid {
                            continue;
                        }
                        if is_default_root && is_empty_cmdline(&entry.path().join("cmdline")) {
                            continue;
                        }
                        let drm_fds = list_drm_fds(&entry.path().join("fd"));
                        if !drm_fds.is_empty() {
                            candidate_pids.push((pid, drm_fds));
                        }
                    }
                }
            }
        }
    }

    let fdinfo_section = edgetop_core::prof::section("gpu.fdinfo");
    let mut total_engine_ns = 0u64;
    let mut total_vram_bytes = 0u64;
    let mut found_drm = false;

    // Idle clients are read every `IDLE_CLIENT_POLL`; in between their last values are summed.
    let mut last_reads = if is_default_root {
        GPU_CLIENT_READS
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut next_reads = Vec::with_capacity(candidate_pids.len());
    let prev_call = PREV_GPU_ENGINE
        .lock()
        .ok()
        .and_then(|g| g.map(|p| p.timestamp));
    let mut engine_ns_before_prev = 0u64;

    // Read fdinfo of the deduplicated DRM fds using stack buffers.
    let mut fdinfo_buf = [0u8; 2048];
    for (pid, fds) in candidate_pids {
        let last = last_reads
            .iter()
            .position(|r| r.pid == pid)
            .map(|i| last_reads.swap_remove(i));
        let last = match last {
            Some(r) if !r.is_due(&fds, now) => {
                found_drm = true;
                total_engine_ns = total_engine_ns.saturating_add(r.engine_ns);
                total_vram_bytes = total_vram_bytes.saturating_add(r.mem_bytes);
                next_reads.push(r);
                continue;
            }
            other => other,
        };
        let mut pid_found = false;
        let fdinfo_dir = resolve_sysfs_path(format!("/proc/{}/fdinfo", pid));
        #[cfg(unix)]
        let dir_file = File::open(&fdinfo_dir).ok();
        let mut max_pid_ns = 0u64;
        let mut max_pid_mem = 0u64;
        for fd in &fds {
            let fallback_vec;
            #[cfg(unix)]
            let bytes_opt = if let Some(ref df) = dir_file {
                use std::os::unix::io::AsRawFd;
                match read_file_at_stack(df.as_raw_fd(), fd.as_bytes(), &mut fdinfo_buf) {
                    Some(b) => Some(b),
                    None => {
                        fallback_vec = fs::read(fdinfo_dir.join(fd)).ok();
                        fallback_vec.as_deref()
                    }
                }
            } else {
                None
            };
            #[cfg(not(unix))]
            let bytes_opt = match read_small_file_stack(&fdinfo_dir.join(fd), &mut fdinfo_buf) {
                Some(b) if b.len() < fdinfo_buf.len() => Some(b),
                _ => {
                    fallback_vec = fs::read(fdinfo_dir.join(fd)).ok();
                    fallback_vec.as_deref()
                }
            };

            if let Some(bytes) = bytes_opt {
                if let Ok(content) = std::str::from_utf8(bytes) {
                    if let Some((ns, mem)) = parse_drm_fdinfo(content) {
                        found_drm = true;
                        pid_found = true;
                        max_pid_ns = max_pid_ns.max(ns);
                        max_pid_mem = max_pid_mem.max(mem);
                    }
                }
            }
        }
        total_engine_ns = total_engine_ns.saturating_add(max_pid_ns);
        total_vram_bytes = total_vram_bytes.saturating_add(max_pid_mem);
        if is_default_root && pid_found {
            if let (Some(r), Some(prev_call)) = (&last, prev_call) {
                if r.fds == fds && max_pid_ns >= r.engine_ns {
                    engine_ns_before_prev += engine_ns_before_prev_call(
                        max_pid_ns - r.engine_ns,
                        r.read_at,
                        prev_call,
                        now,
                    );
                }
            }
            next_reads.push(ClientRead::after_read(
                last.as_ref(),
                pid,
                fds,
                max_pid_ns,
                max_pid_mem,
                now,
            ));
        }
    }
    if is_default_root {
        if let Ok(mut g) = GPU_CLIENT_READS.lock() {
            *g = next_reads;
        }
    }

    drop(fdinfo_section);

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
                let delta_ns =
                    (total_engine_ns - prev.engine_ns).saturating_sub(engine_ns_before_prev);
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
    fn test_idle_client_polled_every_2s() {
        let t0 = Instant::now();
        let fds = || vec!["15".to_string(), "21".to_string()];
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // Three reads with the same values make the client idle.
        let mut r = ClientRead::after_read(None, 7, fds(), 500, 4096, at(0));
        assert!(r.is_due(&fds(), at(1000)));
        r = ClientRead::after_read(Some(&r), 7, fds(), 500, 4096, at(1000));
        assert!(r.is_due(&fds(), at(2000)));
        r = ClientRead::after_read(Some(&r), 7, fds(), 500, 4096, at(2000));
        assert_eq!(r.same_reads, 3);
        // Idle: skipped on the next 1 s tick, read on the 2nd (tick jitter of a few ms included).
        assert!(!r.is_due(&fds(), at(3000)));
        assert!(r.is_due(&fds(), at(3995)));
        // Other fds (a relist changed them) are read at once.
        assert!(r.is_due(&["15".to_string()], at(2500)));
        // Any change of engine time or memory makes it active again.
        let busy = ClientRead::after_read(Some(&r), 7, fds(), 900, 4096, at(4000));
        assert_eq!(busy.same_reads, 1);
        assert!(busy.is_due(&fds(), at(5000)));
        let alloc = ClientRead::after_read(Some(&r), 7, fds(), 500, 8192, at(4000));
        assert_eq!(alloc.same_reads, 1);
    }

    #[test]
    fn test_idle_client_needs_1_9s_at_200ms_ticks() {
        let t0 = Instant::now();
        let fds = || vec!["15".to_string()];
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // A client that pauses for 0.4 s (3 reads at 200 ms) is not idle yet.
        let mut r = ClientRead::after_read(None, 7, fds(), 500, 4096, at(0));
        r = ClientRead::after_read(Some(&r), 7, fds(), 500, 4096, at(200));
        r = ClientRead::after_read(Some(&r), 7, fds(), 500, 4096, at(400));
        assert_eq!(r.same_reads, 3);
        assert!(r.is_due(&fds(), at(600)));
        // Unchanged values: read on every tick until 1.9 s have passed since the first read with
        // them, then every `IDLE_CLIENT_POLL` (every 10th 200 ms tick).
        let mut read_ticks = Vec::new();
        for tick in 3..=30u64 {
            let now = at(tick * 200);
            if r.is_due(&fds(), now) {
                read_ticks.push(tick);
                r = ClientRead::after_read(Some(&r), 7, fds(), 500, 4096, now);
            }
        }
        let mut expected: Vec<u64> = (3..=9).collect();
        expected.extend([19, 29]);
        assert_eq!(read_ticks, expected);

        // A bursty client (engine time grows once per second) is read on every 200 ms tick.
        let mut r = ClientRead::after_read(None, 8, fds(), 0, 4096, at(0));
        for tick in 1..=50u64 {
            let now = at(tick * 200);
            assert!(
                r.is_due(&fds(), now),
                "bursty client skipped at tick {tick}"
            );
            r = ClientRead::after_read(Some(&r), 8, fds(), tick / 5 * 1_000_000, 4096, now);
        }
    }

    #[test]
    fn test_engine_ns_before_prev_call() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // Read every call: all of the delta belongs to this call.
        assert_eq!(
            engine_ns_before_prev_call(1_000, at(1000), at(1000), at(2000)),
            0
        );
        // Last read 2 s ago, previous call 1 s ago: half belongs before it.
        assert_eq!(
            engine_ns_before_prev_call(800_000_000, at(0), at(1000), at(2000)),
            400_000_000
        );
        // 200 ms ticks, last read 2 s ago: 9 of 10 parts belong before the previous call.
        assert_eq!(
            engine_ns_before_prev_call(1_000_000_000, at(0), at(1800), at(2000)),
            900_000_000
        );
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
