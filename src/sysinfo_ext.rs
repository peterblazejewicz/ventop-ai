// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use crate::file_cache::{is_default_sysfs_root, read_cached_bytes_with, read_cached_u64};
use edgetop_core::prof;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use sysinfo::{Process, System};

// Global cache for UID to username mappings
static USER_CACHE: Mutex<Option<HashMap<u32, String>>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessSortMode {
    CpuDesc,
    MemoryDesc,
    PidAsc,
    NameAsc,
}

#[derive(Debug, Clone)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub user: String,
    pub cpu: f32,
    pub mem: f32,
    pub nice: i32,
    pub cpu_core: u32,
    pub state: char,
    pub num_threads: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ZramInfo {
    pub orig_data_size: u64,
    pub compr_data_size: u64,
    pub used: u64,
    pub limit: u64,
}

struct ProcStatInfo {
    state: char,
    nice: i32,
    num_threads: u32,
    cpu_core: u32,
}

fn parse_stat_summary(stat_bytes: &[u8]) -> Option<(char, i32, u32, u32)> {
    let rparen = stat_bytes.iter().rposition(|&b| b == b')')?;
    let rest = std::str::from_utf8(&stat_bytes[rparen + 1..]).ok()?;
    let mut fields = rest.split_whitespace();
    let state = fields.next()?.chars().next().unwrap_or('U');
    let nice = fields
        .nth(15)
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(0);
    let num_threads = fields
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1)
        .max(1);
    let cpu_core = fields
        .nth(18)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    Some((state, nice, num_threads, cpu_core))
}

fn parse_proc_stat(pid: u32) -> ProcStatInfo {
    let stat_path = format!("/proc/{}/stat", pid);
    const STAT_BUF_LEN: usize = 1024;
    let mut buf = [0u8; STAT_BUF_LEN];
    let fallback;
    let bytes_opt =
        match crate::proc_scan::read_small_file_stack(std::path::Path::new(&stat_path), &mut buf) {
            Some(b) if b.len() < STAT_BUF_LEN => Some(b),
            _ => {
                fallback = fs::read(&stat_path).ok();
                fallback.as_deref()
            }
        };
    if let Some(bytes) = bytes_opt {
        if let Some((state, nice, num_threads, cpu_core)) = parse_stat_summary(bytes) {
            return ProcStatInfo {
                state,
                nice,
                num_threads,
                cpu_core,
            };
        }
    }
    ProcStatInfo {
        state: 'U',
        nice: 0,
        num_threads: 1,
        cpu_core: 0,
    }
}

/// Get top processes with configurable sorting
pub fn get_top_processes(
    sys: &System,
    count: usize,
    sort_mode: ProcessSortMode,
) -> Vec<ProcessInfo> {
    // First pass: collect minimal info for userspace main processes and sort
    let mut minimal_processes: Vec<_> = sys
        .processes()
        .iter()
        .filter(|(_, process)| {
            // Skip kernel worker threads (kworker, rcu_preempt, migration, sugov, etc.)
            // and secondary userland threads before sorting or hitting /proc/<pid>
            if process.thread_kind().is_some() {
                return false;
            }
            if process.memory() == 0 && process.cmd().is_empty() {
                return false;
            }
            true
        })
        .map(|(pid, process)| {
            (
                pid.as_u32(),
                process,
                process.cpu_usage(),
                process.memory() as f32 / sys.total_memory() as f32 * 100.0,
            )
        })
        .collect();

    // Sort minimal list based on selected mode
    use std::cmp::Ordering;
    match sort_mode {
        ProcessSortMode::CpuDesc => {
            minimal_processes.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(Ordering::Equal));
        }
        ProcessSortMode::MemoryDesc => {
            minimal_processes.sort_by(|a, b| b.3.partial_cmp(&a.3).unwrap_or(Ordering::Equal));
        }
        ProcessSortMode::PidAsc => {
            minimal_processes.sort_by_key(|p| p.0);
        }
        ProcessSortMode::NameAsc => {
            minimal_processes.sort_by(|a, b| {
                a.1.name()
                    .to_string_lossy()
                    .to_lowercase()
                    .cmp(&b.1.name().to_string_lossy().to_lowercase())
            });
        }
    }

    // Second pass: parse /proc/[pid]/stat once per top process
    let mut results = Vec::with_capacity(count);
    for (pid_u32, process, cpu, mem) in minimal_processes {
        let name = process.name().to_string_lossy().to_string();
        let user = get_process_user(process);
        let stat = parse_proc_stat(pid_u32);

        results.push(ProcessInfo {
            pid: pid_u32,
            name,
            user,
            cpu,
            mem,
            nice: stat.nice,
            cpu_core: stat.cpu_core,
            state: stat.state,
            num_threads: stat.num_threads,
        });

        if results.len() >= count {
            break;
        }
    }
    results
}

/// Helper to extract fields after the command name from /proc/[pid]/stat content.
/// The command name in field 2 is enclosed in parentheses and may contain spaces or parentheses.
/// Returns the remaining whitespace-separated fields starting at field 3 (state).
///
/// Test-only: the reference parser that the stack-buffered task stat readers are checked
/// against (`test_parse_stat_summary_and_task_stat_bytes_parity`).
#[cfg(test)]
fn parse_stat_after_comm(stat_content: &str) -> Option<Vec<&str>> {
    let rparen = stat_content.rfind(')')?;
    let rest = &stat_content[rparen + 1..];
    Some(rest.split_whitespace().collect())
}

fn get_process_user(process: &Process) -> String {
    if let Some(uid) = process.user_id() {
        let uid_num = **uid;

        let mut cache = USER_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if cache.is_none() {
            *cache = Some(HashMap::new());
        }

        let cache_map = cache.as_mut().unwrap();

        if let Some(username) = cache_map.get(&uid_num) {
            return username.clone();
        }

        let username = nix::unistd::User::from_uid(nix::unistd::Uid::from_raw(uid_num))
            .ok()
            .flatten()
            .map(|u| u.name)
            .unwrap_or_else(|| uid_num.to_string());

        cache_map.insert(uid_num, username.clone());
        username
    } else {
        "-".to_string()
    }
}

pub fn get_zram_info() -> Option<ZramInfo> {
    let zram_dirs = ["/sys/block/zram0", "/sys/block/zram1"];

    for dir in &zram_dirs {
        let orig_path = format!("{}/orig_data_size", dir);
        let compr_path = format!("{}/compr_data_size", dir);
        let mem_used_path = format!("{}/mem_used_total", dir);
        let disksize_path = format!("{}/disksize", dir);

        if let (Some(orig_val), Some(compr_val), Some(used_val), Some(limit_val)) = (
            read_cached_u64(&orig_path),
            read_cached_u64(&compr_path),
            read_cached_u64(&mem_used_path),
            read_cached_u64(&disksize_path),
        ) {
            return Some(ZramInfo {
                orig_data_size: orig_val,
                compr_data_size: compr_val,
                used: used_val,
                limit: limit_val,
            });
        }
    }

    None
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuStats {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

impl CpuStats {
    /// Sum of the time fields, the total that sysinfo divides process CPU time by
    /// (guest time is already part of user and nice).
    pub fn total_ticks(&self) -> u64 {
        self.user
            .saturating_add(self.nice)
            .saturating_add(self.system)
            .saturating_add(self.idle)
            .saturating_add(self.iowait)
            .saturating_add(self.irq)
            .saturating_add(self.softirq)
            .saturating_add(self.steal)
    }
}

pub fn get_cpu_stats() -> CpuStats {
    read_cached_bytes_with("/proc/stat", parse_cpu_stats).unwrap_or_default()
}

/// The aggregate `cpu ` row of `/proc/stat`.
fn parse_cpu_stats(bytes: &[u8]) -> CpuStats {
    let mut stats = CpuStats::default();
    if let Ok(content) = std::str::from_utf8(bytes) {
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("cpu ") {
                let mut parts = rest.split_whitespace();
                if let (Some(u), Some(ni), Some(s), Some(id), Some(io), Some(irq), Some(si)) = (
                    parts.next(),
                    parts.next(),
                    parts.next(),
                    parts.next(),
                    parts.next(),
                    parts.next(),
                    parts.next(),
                ) {
                    stats.user = u.parse().unwrap_or(0);
                    stats.nice = ni.parse().unwrap_or(0);
                    stats.system = s.parse().unwrap_or(0);
                    stats.idle = id.parse().unwrap_or(0);
                    stats.iowait = io.parse().unwrap_or(0);
                    stats.irq = irq.parse().unwrap_or(0);
                    stats.softirq = si.parse().unwrap_or(0);
                    stats.steal = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                }
                break;
            }
        }
    }
    stats
}

/// The ten time fields of a `/proc/stat` row as sysinfo keeps them: guest time is taken out of
/// user and nice (the kernel counts it in both).
#[derive(Default, Debug, Clone, Copy)]
struct CoreTimes {
    user: u64,
    nice: u64,
    system: u64,
    idle: u64,
    iowait: u64,
    irq: u64,
    softirq: u64,
    steal: u64,
    guest: u64,
    guest_nice: u64,
}

impl CoreTimes {
    fn from_fields(f: &[u64; 10]) -> Self {
        Self {
            user: f[0].saturating_sub(f[8]),
            nice: f[1].saturating_sub(f[9]),
            system: f[2],
            idle: f[3],
            iowait: f[4],
            irq: f[5],
            softirq: f[6],
            steal: f[7],
            guest: f[8],
            guest_nice: f[9],
        }
    }

    fn system_time(&self) -> u64 {
        self.system
            .saturating_add(self.irq)
            .saturating_add(self.softirq)
    }

    fn virtual_time(&self) -> u64 {
        self.guest.saturating_add(self.guest_nice)
    }

    fn total_time(&self) -> u64 {
        self.user
            .saturating_add(self.nice)
            .saturating_add(self.system_time())
            .saturating_add(self.idle.saturating_add(self.iowait))
            .saturating_add(self.virtual_time())
            .saturating_add(self.steal)
    }
}

/// One core's usage, computed as sysinfo 0.37 does (`CpuUsage::set`, `src/unix/linux/cpu.rs`):
/// busy time (all but idle and iowait) over total time since the previous sample, in f32, at most
/// 100. 0 until the core has a previous sample.
#[derive(Default, Debug, Clone, Copy)]
struct CoreUsage {
    new: CoreTimes,
    percent: f32,
}

impl CoreUsage {
    fn first(f: &[u64; 10]) -> Self {
        Self {
            new: CoreTimes::from_fields(f),
            percent: 0.0,
        }
    }

    fn update(&mut self, f: &[u64; 10]) {
        let old = self.new;
        self.new = CoreTimes::from_fields(f);
        let new = &self.new;
        let (total_time, old_total_time) = (new.total_time(), old.total_time());
        let nice_period = new.nice.saturating_sub(old.nice);
        let user_period = new.user.saturating_sub(old.user);
        let steal_period = new.steal.saturating_sub(old.steal);
        let guest_period = new.virtual_time().saturating_sub(old.virtual_time());
        let system_period = new.system_time().saturating_sub(old.system_time());
        let total = if total_time > old_total_time {
            (total_time - old_total_time) as f32
        } else {
            1.
        };
        let nice = nice_period as f32 / total;
        let user = user_period as f32 / total;
        let system = system_period as f32 / total;
        let irq = (steal_period + guest_period) as f32 / total;
        self.percent = ((nice + user + system + irq) * 100.).min(100.);
    }
}

/// `/proc/meminfo` fields in bytes, kept and derived as sysinfo 0.37 does
/// (`refresh_memory_specifics`, `src/unix/linux/system.rs`): a key missing from a later read keeps
/// its last value; without `MemAvailable` (Linux < 3.14) available is
/// free + buffers + cached + reclaimable slab - shmem.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemInfo {
    pub total: u64,
    pub free: u64,
    pub available: u64,
    buffers: u64,
    page_cache: u64,
    shmem: u64,
    slab_reclaimable: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}

impl MemInfo {
    /// sysinfo `used_memory`: total - available.
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }

    /// sysinfo `used_swap`: swap total - swap free.
    pub fn used_swap(&self) -> u64 {
        self.swap_total.saturating_sub(self.swap_free)
    }

    fn update_from(&mut self, bytes: &[u8]) {
        let Ok(content) = std::str::from_utf8(bytes) else {
            return;
        };
        let mut mem_available_found = false;
        for line in content.split('\n') {
            let mut split = line.split(':');
            let (Some(key), Some(value)) = (split.next(), split.next()) else {
                continue;
            };
            let Some(Ok(value_kib)) = value.trim_start().split(' ').next().map(str::parse::<u64>)
            else {
                continue;
            };
            let field = match key {
                "MemTotal" => &mut self.total,
                "MemFree" => &mut self.free,
                "MemAvailable" => {
                    mem_available_found = true;
                    &mut self.available
                }
                "Buffers" => &mut self.buffers,
                "Cached" => &mut self.page_cache,
                "Shmem" => &mut self.shmem,
                "SReclaimable" => &mut self.slab_reclaimable,
                "SwapTotal" => &mut self.swap_total,
                "SwapFree" => &mut self.swap_free,
                _ => continue,
            };
            *field = value_kib.saturating_mul(1_024);
        }
        if !mem_available_found {
            self.available = self
                .free
                .saturating_add(self.buffers)
                .saturating_add(self.page_cache)
                .saturating_add(self.slab_reclaimable)
                .saturating_sub(self.shmem);
        }
    }
}

/// Per-core CPU %, the aggregate `/proc/stat` row and `/proc/meminfo` from one read of each file
/// per tick. It replaces `System::refresh_cpu_usage` + `refresh_memory`: sysinfo read
/// `/proc/stat` a second time for the per-core rows next to `cpu.stat` (X31). Per-core values
/// follow sysinfo's rules: cores are positional rows fixed at the first read, and a read less
/// than [`sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`] after the last update keeps the last values.
#[derive(Default, Debug)]
pub struct CpuMemSampler {
    cores: Vec<CoreUsage>,
    last_core_update: Option<Instant>,
    stat: Option<CpuStats>,
    mem: MemInfo,
}

impl CpuMemSampler {
    /// Reads `/proc/stat` and `/proc/meminfo` once each.
    pub fn refresh(&mut self) {
        let update_cores = self
            .last_core_update
            .is_none_or(|t| t.elapsed() >= sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        if update_cores {
            self.last_core_update = Some(Instant::now());
        }
        let cores = &mut self.cores;
        self.stat = Some(
            read_cached_bytes_with("/proc/stat", |bytes| {
                if update_cores {
                    update_core_usage(cores, bytes);
                }
                parse_cpu_stats(bytes)
            })
            .unwrap_or_default(),
        );
        let mem = &mut self.mem;
        let _ = read_cached_bytes_with("/proc/meminfo", |bytes| mem.update_from(bytes));
    }

    /// The aggregate row of the last [`refresh`](Self::refresh); `None` before the first.
    pub fn cpu_stats(&self) -> Option<CpuStats> {
        self.stat
    }

    pub fn per_core_pct(&self) -> Vec<f32> {
        self.cores.iter().map(|c| c.percent).collect()
    }

    /// Number of cores, as sysinfo's `cpus().len()`.
    pub fn ncpus(&self) -> usize {
        self.cores.len()
    }

    pub fn memory(&self) -> &MemInfo {
        &self.mem
    }
}

/// The `cpuN` rows that follow the aggregate row, as sysinfo reads them (missing fields are 0).
fn update_core_usage(cores: &mut Vec<CoreUsage>, bytes: &[u8]) {
    let mut lines = bytes.split(|&b| b == b'\n');
    if !lines.next().is_some_and(|l| l.starts_with(b"cpu ")) {
        return;
    }
    let first = cores.is_empty();
    for (i, line) in lines.enumerate() {
        if line.len() < 3 || &line[..3] != b"cpu" {
            break;
        }
        let mut f = [0u64; 10];
        let mut parts = line.split(|&b| b == b' ').filter(|s| !s.is_empty()).skip(1);
        for v in f.iter_mut() {
            *v = parts
                .next()
                .and_then(|p| std::str::from_utf8(p).ok())
                .and_then(|p| p.parse().ok())
                .unwrap_or(0);
        }
        if first {
            cores.push(CoreUsage::first(&f));
        } else if let Some(core) = cores.get_mut(i) {
            core.update(&f);
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ThreadPlacement {
    pub tid: u32,
    pub name: String,
    pub cpu_core: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessAffinityProfile {
    pub pid: u32,
    pub name: String,
    pub cmdline: String,
    pub cpu_pct: f32,
    pub big_cores_cpu_pct: f32,    // CPU % attributed to Big/Prime cores
    pub little_cores_cpu_pct: f32, // CPU % attributed to Little cores
    pub rss_bytes: u64,
    pub rss_mb: u64,
    pub thread_count: usize,
    pub little_cores_count: usize, // Little cores
    pub big_cores_count: usize,    // Big / Prime cores
    pub core_distribution: HashMap<String, usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<ThreadPlacement>,
}

/// Identifies Big/Prime cores. Queries dynamic CPU topology from hardware discovery,
/// falling back to the standard Arduino Ventuno Q layout (Cores 0-3 Big, Cores 4-7 Little).
pub fn is_ventuno_big_core(core: u32) -> bool {
    crate::hardware::is_big_core(core)
}

/// Extract `(comm_name, utime + stime, cpu_core)` from `/proc/<pid>/task/<tid>/stat` bytes
/// without allocating a `Vec<&str>`, handling arbitrary/non-UTF8 `comm` bytes safely.
fn parse_task_stat_bytes<'a>(
    stat_bytes: &'a [u8],
    need_name: bool,
) -> Option<(Option<std::borrow::Cow<'a, str>>, u64, u32)> {
    let rparen = stat_bytes.iter().rposition(|&b| b == b')')?;
    let name = if need_name {
        let lparen = stat_bytes[..rparen].iter().position(|&b| b == b'(')?;
        let raw_name = &stat_bytes[lparen + 1..rparen];
        let decoded = match std::str::from_utf8(raw_name) {
            Ok(s) => std::borrow::Cow::Borrowed(s.trim()),
            Err(_) => std::borrow::Cow::Owned(String::from_utf8_lossy(raw_name).trim().to_string()),
        };
        Some(decoded)
    } else {
        None
    };

    let rest = std::str::from_utf8(&stat_bytes[rparen + 1..]).ok()?;
    let mut fields = rest.split_whitespace();
    let utime = fields
        .nth(11)
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let stime = fields
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let cpu_core = fields
        .nth(23)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    Some((name, utime.saturating_add(stime), cpu_core))
}

/// Read thread-level placement and affinity for a specific PID, optionally collecting
/// per-thread entries (`include_threads`). Never opens `task/<tid>/comm` since thread names
/// live inside `task/<tid>/stat`.
pub fn get_process_threads_placement_with_predicate_opts<F>(
    pid: u32,
    is_big_core: F,
    include_threads: bool,
) -> (
    Vec<ThreadPlacement>,
    HashMap<String, usize>,
    usize,
    usize,
    u64,
    u64,
)
where
    F: Fn(u32) -> bool,
{
    let mut threads = Vec::new();
    let mut distribution = HashMap::new();
    let mut core_counts = [0usize; 32];
    let mut little_count = 0;
    let mut big_count = 0;
    let mut little_ticks = 0u64;
    let mut big_ticks = 0u64;

    let task_dir = format!("/proc/{}/task", pid);
    #[cfg(unix)]
    let task_dir_file = fs::File::open(&task_dir).ok();
    let mut stat_buf = [0u8; 1024];

    if let Ok(entries) = fs::read_dir(&task_dir) {
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let tid_str = file_name.to_string_lossy();
            let Ok(tid) = tid_str.parse::<u32>() else {
                continue;
            };

            let fallback;
            #[cfg(unix)]
            let stat_bytes_opt = if let Some(ref df) = task_dir_file {
                use std::os::unix::io::AsRawFd;
                let mut rel = [0u8; 32];
                let tid_bytes = tid_str.as_bytes();
                if tid_bytes.len() + 5 < rel.len() {
                    rel[..tid_bytes.len()].copy_from_slice(tid_bytes);
                    rel[tid_bytes.len()..tid_bytes.len() + 5].copy_from_slice(b"/stat");
                    match crate::proc_scan::read_file_at_stack(
                        df.as_raw_fd(),
                        &rel[..tid_bytes.len() + 5],
                        &mut stat_buf,
                    ) {
                        Some(b) => Some(b),
                        None => {
                            fallback = fs::read(entry.path().join("stat")).ok();
                            fallback.as_deref()
                        }
                    }
                } else {
                    fallback = fs::read(entry.path().join("stat")).ok();
                    fallback.as_deref()
                }
            } else {
                fallback = fs::read(entry.path().join("stat")).ok();
                fallback.as_deref()
            };
            #[cfg(not(unix))]
            let stat_buf_len = stat_buf.len();
            #[cfg(not(unix))]
            let stat_bytes_opt = match crate::proc_scan::read_small_file_stack(
                &entry.path().join("stat"),
                &mut stat_buf,
            ) {
                Some(b) if b.len() < stat_buf_len => Some(b),
                _ => {
                    fallback = fs::read(entry.path().join("stat")).ok();
                    fallback.as_deref()
                }
            };

            let (name_opt, thread_ticks, cpu_core) = stat_bytes_opt
                .and_then(|b| parse_task_stat_bytes(b, include_threads))
                .unwrap_or((None, 0, 0));

            if is_big_core(cpu_core) {
                big_count += 1;
                big_ticks += thread_ticks;
            } else {
                little_count += 1;
                little_ticks += thread_ticks;
            }

            if (cpu_core as usize) < core_counts.len() {
                core_counts[cpu_core as usize] += 1;
            } else {
                let core_key = format!("core{}", cpu_core);
                *distribution.entry(core_key).or_insert(0) += 1;
            }

            if include_threads {
                threads.push(ThreadPlacement {
                    tid,
                    name: name_opt
                        .map(|c| c.into_owned())
                        .unwrap_or_else(|| "unknown".to_string()),
                    cpu_core,
                });
            }
        }
    }

    for (core_idx, &count) in core_counts.iter().enumerate() {
        if count > 0 {
            distribution.insert(format!("core{}", core_idx), count);
        }
    }

    if include_threads {
        threads.sort_by_key(|t| t.tid);
    }
    (
        threads,
        distribution,
        little_count,
        big_count,
        little_ticks,
        big_ticks,
    )
}

/// Parse /proc/[pid]/status content to determine if this PID is a secondary thread (i.e. Tgid != pid)
pub fn parse_tgid_is_thread(status_content: &str, pid: u32) -> bool {
    for line in status_content.lines() {
        if line.starts_with("Tgid:") {
            if let Some(tgid_str) = line.split_whitespace().nth(1) {
                if let Ok(tgid) = tgid_str.parse::<u32>() {
                    return pid != tgid;
                }
            }
            break;
        }
    }
    false
}

pub fn is_secondary_thread(pid: u32) -> bool {
    let status_path = format!("/proc/{}/status", pid);
    let mut buf = [0u8; 512];
    if let Some(bytes) =
        crate::proc_scan::read_small_file_stack(std::path::Path::new(&status_path), &mut buf)
    {
        if let Ok(content) = std::str::from_utf8(bytes) {
            return parse_tgid_is_thread(content, pid);
        }
    }
    false
}

/// Fields that `--proc` tracking reads through sysinfo (name, exe, argv, CPU, RSS), when the
/// `/proc` fast path is off (fixture sysfs roots, non-Linux).
fn tracked_refresh_kind() -> sysinfo::ProcessRefreshKind {
    // Threads are read from /proc/<pid>/task by get_process_threads_placement_with_predicate_opts.
    sysinfo::ProcessRefreshKind::nothing()
        .without_tasks()
        .with_cpu()
        .with_memory()
        .with_exe(sysinfo::UpdateKind::OnlyIfNotSet)
        .with_cmd(sysinfo::UpdateKind::OnlyIfNotSet)
}

/// Name pre-filter result for one pid of the `--proc` scan.
#[cfg(target_os = "linux")]
struct KnownPid {
    may_match: bool,
    checked: Instant,
    /// `/proc/<pid>/comm` at the last check, lowercase. An `exec` changes it, so a re-check
    /// reads only this file and runs the full check only when it differs.
    comm: String,
    /// Kernel thread (`PF_KTHREAD`). It can never `exec`, so instead of the `comm` re-check it
    /// gets a `stat` re-check after [`TRACK_KTHREAD_RECHECK`], which also sees pid reuse.
    kthread: bool,
    /// `stat` start time at the last `stat` read (first sight, kernel-thread re-check).
    start_time: u64,
    /// Scan generation in which the pid was last listed.
    seen: u32,
}

/// Thread placement of a tracked process from its last `/proc/<pid>/task` scan.
#[cfg(target_os = "linux")]
struct CachedPlacement {
    /// utime + stime and thread count of the process at the scan.
    cpu_ticks: u64,
    num_threads: u32,
    at: Instant,
    distribution: HashMap<String, usize>,
    little_count: usize,
    big_count: usize,
    little_ticks: u64,
    big_ticks: u64,
}

/// A process that the `--proc` fast path refreshes each tick: the fields that sysinfo kept for
/// it, read from `/proc/<pid>/stat` and `statm`. Name, exe and argv are read when the process
/// is first seen; exe and argv again while unset (as sysinfo with `UpdateKind::OnlyIfNotSet`).
#[cfg(target_os = "linux")]
struct TrackedProc {
    pid: u32,
    /// `stat` start time: a different value means that the pid was reused.
    start_time: u64,
    name: String,
    /// Lowercase file name of the `exe` link; `None` while the link is unreadable.
    exe_lower: Option<String>,
    /// Arguments joined with spaces, and the lowercase file name of the first one.
    cmdline: String,
    argv0_lower: String,
    has_cmd: bool,
    is_thread: bool,
    /// [`process_matches_patterns`] decision for the fields above.
    reported: bool,
    utime: u64,
    stime: u64,
    old_utime: u64,
    old_stime: u64,
    num_threads: u32,
    rss_bytes: u64,
    seen: u32,
    placement: Option<CachedPlacement>,
}

#[cfg(target_os = "linux")]
struct TrackScan {
    known: HashMap<u32, KnownPid>,
    tracked: Vec<TrackedProc>,
    generation: u32,
    patterns: Vec<String>,
    patterns_lower: Vec<String>,
    matched: Vec<u32>,
    dirent_buf: Vec<u8>,
    page_size: u64,
    /// The last refresh took the `/proc` fast path (false after a sysinfo fallback refresh).
    direct: bool,
    listing: PidListing,
}

#[cfg(target_os = "linux")]
static TRACK_SCAN: Mutex<Option<TrackScan>> = Mutex::new(None);

/// A pid is name-checked again after this long, so that an `exec` into a tracked binary is seen.
#[cfg(target_os = "linux")]
const TRACK_RECHECK: Duration = Duration::from_secs(5);

/// A kernel thread is re-checked through `stat` after this long: a user process that took its
/// pid (the pid stayed listed in every scan) is then checked as a new process, and a changed
/// `comm` (kworker workqueue suffix) is matched again. First checks are spread over this time.
#[cfg(target_os = "linux")]
const TRACK_KTHREAD_RECHECK: Duration = Duration::from_secs(60);

/// Thread placement reuse window (X08). A tracked process whose utime + stime and thread count
/// did not change since the last `/proc/<pid>/task` scan keeps that scan's thread placement for
/// up to this long. Unchanged utime + stime means it ran less than 2 clock ticks (20 ms) of CPU
/// since then. `Duration::ZERO` scans every tick (no reuse).
#[cfg(target_os = "linux")]
const TRACK_PLACEMENT_MAX_AGE: Duration = Duration::from_secs(5);

/// `PF_KTHREAD` in the `flags` field of `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
const PF_KTHREAD: u64 = 0x0020_0000;

/// Lowercase `comm` with surrounding whitespace removed, in place for ASCII.
fn lower_trimmed(bytes: &mut [u8]) -> std::borrow::Cow<'_, str> {
    if bytes.is_ascii() {
        let mut end = bytes.len();
        while end > 0 && bytes[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        let mut start = 0usize;
        while start < end && bytes[start].is_ascii_whitespace() {
            start += 1;
        }
        bytes[start..end].make_ascii_lowercase();
        std::borrow::Cow::Borrowed(std::str::from_utf8(&bytes[start..end]).unwrap_or(""))
    } else {
        std::borrow::Cow::Owned(String::from_utf8_lossy(bytes).trim().to_lowercase())
    }
}

/// `<pid>/<file>` relative to a `/proc` directory descriptor, in a stack buffer.
#[cfg(target_os = "linux")]
fn pid_rel_path<'a>(pid: u32, file: &[u8], out: &'a mut [u8; 32]) -> &'a [u8] {
    use std::io::Write;
    let mut cur = std::io::Cursor::new(&mut out[..]);
    // A u32 and a file name of at most 8 bytes fit into 32 bytes.
    let _ = write!(cur, "{}", pid);
    let _ = cur.write_all(b"/");
    let _ = cur.write_all(file);
    let n = cur.position() as usize;
    &out[..n]
}

#[cfg(target_os = "linux")]
fn read_comm_lower_at_buf<'a>(
    proc_dir_fd: i32,
    pid: u32,
    buf: &'a mut [u8; 64],
) -> std::borrow::Cow<'a, str> {
    let mut rel = [0u8; 32];
    let rel = pid_rel_path(pid, b"comm", &mut rel);
    let n = match crate::proc_scan::read_file_at_stack(proc_dir_fd, rel, buf) {
        Some(bytes) => bytes.len(),
        None => return std::borrow::Cow::Borrowed(""),
    };
    lower_trimmed(&mut buf[..n])
}

/// Read `/proc/<pid>/<file>` relative to the `/proc` descriptor into `buf`, or whole into
/// `spill` when it is larger than `buf` (or the stack read failed).
#[cfg(target_os = "linux")]
fn read_pid_file<'a>(
    proc_fd: i32,
    pid: u32,
    file: &str,
    buf: &'a mut [u8],
    spill: &'a mut Vec<u8>,
) -> Option<&'a mut [u8]> {
    let mut rel = [0u8; 32];
    let rel = pid_rel_path(pid, file.as_bytes(), &mut rel);
    if let Some(n) = crate::proc_scan::read_file_at_stack(proc_fd, rel, buf).map(|b| b.len()) {
        return Some(&mut buf[..n]);
    }
    *spill = fs::read(format!("/proc/{}/{}", pid, file)).ok()?;
    Some(&mut spill[..])
}

/// Lowercase comm, kernel-thread flag and start time of a pid from its `stat`.
#[cfg(target_os = "linux")]
fn stat_identity(
    proc_fd: i32,
    pid: u32,
    buf: &mut [u8],
    spill: &mut Vec<u8>,
) -> Option<(String, bool, u64)> {
    let bytes = read_pid_file(proc_fd, pid, "stat", buf, spill)?;
    let st = parse_pid_stat(bytes)?;
    let comm = lower_trimmed(&mut bytes[st.comm]).into_owned();
    Some((comm, st.flags & PF_KTHREAD != 0, st.start_time))
}

/// Pre-filter entry for a pid seen for the first time (or reused): `identity` is from
/// [`stat_identity`], `None` when `stat` was unreadable.
#[cfg(target_os = "linux")]
fn new_known_pid(
    pid: u32,
    identity: Option<(String, bool, u64)>,
    me: u32,
    patterns_lower: &[String],
    now: Instant,
    generation: u32,
) -> KnownPid {
    let (comm, kthread, start_time) = identity.unwrap_or_default();
    // A kernel thread has no exe link and an empty cmdline: only comm can match.
    let may_match = pid != me
        && if kthread {
            kthread_may_match(&comm, patterns_lower)
        } else {
            pid_may_match(pid, &comm, patterns_lower)
        };
    // Spread the kernel-thread re-checks over TRACK_KTHREAD_RECHECK by pid.
    let checked = if kthread {
        let offset = u64::from(pid) % TRACK_KTHREAD_RECHECK.as_secs().max(1);
        now.checked_sub(Duration::from_secs(offset)).unwrap_or(now)
    } else {
        now
    };
    KnownPid {
        may_match,
        checked,
        comm,
        kthread,
        start_time,
        seen: generation,
    }
}

#[cfg(target_os = "linux")]
fn kthread_may_match(comm: &str, patterns_lower: &[String]) -> bool {
    !comm.is_empty() && patterns_lower.iter().any(|p| comm.contains(p.as_str()))
}

/// The fields of `/proc/<pid>/stat` that `--proc` tracking reads.
#[derive(Debug, PartialEq, Eq)]
struct PidStat {
    /// Byte range of `comm` in the parsed buffer.
    comm: std::ops::Range<usize>,
    flags: u64,
    utime: u64,
    stime: u64,
    num_threads: u32,
    start_time: u64,
    rss_pages: u64,
}

/// Parse `/proc/<pid>/stat` as sysinfo does: `comm` is everything between `<pid> (` and the
/// last `)`, the other fields are separated by whitespace.
fn parse_pid_stat(stat: &[u8]) -> Option<PidStat> {
    let sp = stat.iter().position(|&b| b == b' ')?;
    let rparen = stat.iter().rposition(|&b| b == b')')?;
    if rparen <= sp {
        return None;
    }
    let comm_start = if stat[sp + 1] == b'(' { sp + 2 } else { sp + 1 };
    let rest = std::str::from_utf8(&stat[rparen + 1..]).ok()?;
    // fields[0] is field 3 (state) of proc(5).
    let mut fields = [""; 22];
    let mut n = 0usize;
    for (slot, s) in fields.iter_mut().zip(rest.split_whitespace()) {
        *slot = s;
        n += 1;
    }
    if n < fields.len() {
        return None;
    }
    let num = |i: usize| fields[i].parse::<u64>().unwrap_or(0);
    Some(PidStat {
        comm: comm_start..rparen,
        flags: num(6),
        utime: num(11),
        stime: num(12),
        num_threads: num(17).min(u32::MAX as u64) as u32,
        start_time: num(19),
        rss_pages: num(21),
    })
}

/// Resident pages from `/proc/<pid>/statm` (second field), as sysinfo reads them.
fn parse_statm_resident(statm: &[u8]) -> Option<u64> {
    let field = statm.split(|&b| b == b' ').nth(1)?;
    let field = field.strip_suffix(b"\n").unwrap_or(field);
    if field.is_empty() || !field.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(field).ok()?.parse().ok()
}

/// Call `f(name, d_off, batch_start)` for each entry of the directory open as `dir_fd`, from its
/// current position, read with `getdents64` into `buf`, without an allocation per entry.
/// `batch_start` is true for the first entry of each `getdents64` call. Stops when `f` returns
/// false. Returns false on a read error.
#[cfg(target_os = "linux")]
fn for_each_dirent(
    dir_fd: i32,
    buf: &mut [u8],
    mut f: impl FnMut(&[u8], i64, bool) -> bool,
) -> bool {
    // struct linux_dirent64: u64 d_ino, i64 d_off, u16 d_reclen, u8 d_type, char d_name[].
    const NAME_OFF: usize = 19;
    loop {
        // SAFETY: `buf` is writable memory of `buf.len()` bytes and `dir_fd` an open directory.
        let n = unsafe {
            libc::syscall(
                libc::SYS_getdents64,
                dir_fd,
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
            )
        };
        if n < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return false;
        }
        if n == 0 {
            return true;
        }
        let filled = &buf[..(n as usize).min(buf.len())];
        let mut off = 0usize;
        while off + NAME_OFF <= filled.len() {
            let reclen = u16::from_ne_bytes([filled[off + 16], filled[off + 17]]) as usize;
            if reclen <= NAME_OFF || off + reclen > filled.len() {
                return false;
            }
            let mut d_off = [0u8; 8];
            d_off.copy_from_slice(&filled[off + 8..off + 16]);
            let name = &filled[off + NAME_OFF..off + reclen];
            let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            if !f(&name[..end], i64::from_ne_bytes(d_off), off == 0) {
                return true;
            }
            off += reclen;
        }
    }
}

/// A `/proc` entry name that is a pid.
fn parse_pid_name(name: &[u8]) -> Option<u32> {
    std::str::from_utf8(name).ok()?.parse().ok()
}

/// All of `/proc` is listed at least this often, which drops the known pids that exited (X30).
const TRACK_FULL_RELIST: Duration = Duration::from_secs(15);

/// How the directory position of a `/proc` pid entry is known (X30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PidSeek {
    /// Not calibrated yet: full listings only.
    Unknown,
    /// The entry of tgid `p` is at position `p + offset`.
    Offset(i64),
    /// A listing did not follow the calibrated encoding: full listings only, until exit.
    Disabled,
}

/// The `/proc` listing of one `--proc` tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListPlan {
    /// No pid was handed out since the previous listing: list nothing.
    Skip,
    /// List the pids from this one up (seek to its position).
    From(u32),
    /// List all of `/proc`.
    Full,
}

/// What [`PidListing::list`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listed {
    Skipped,
    Partial,
    /// All of `/proc`: a known pid that was not listed has exited.
    Full,
    /// A read error: the pids listed before it were reported.
    Failed,
}

/// The pids that the kernel may have handed out since the previous listing, whose last pid was
/// `cursor`. A known pid in it can be another process now, because a pid that exited stays known
/// until the next full listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReuseWindow {
    /// The previous listing listed all of `/proc` (no last pid): as before X30, no check.
    Nothing,
    /// Last pid unknown now: every pid.
    All,
    /// `after < pid <= upto`.
    After { after: u32, upto: u32 },
    /// The pid counter wrapped: `pid > after` or `pid <= upto`.
    Wrapped { after: u32, upto: u32 },
}

impl ReuseWindow {
    fn new(cursor: Option<u32>, last_pid: Option<u32>) -> Self {
        match (cursor, last_pid) {
            (None, _) => Self::Nothing,
            (Some(_), None) => Self::All,
            (Some(after), Some(upto)) if upto >= after => Self::After { after, upto },
            (Some(after), Some(upto)) => Self::Wrapped { after, upto },
        }
    }

    fn contains(self, pid: u32) -> bool {
        match self {
            Self::Nothing => false,
            Self::All => true,
            Self::After { after, upto } => pid > after && pid <= upto,
            Self::Wrapped { after, upto } => pid > after || pid <= upto,
        }
    }
}

/// Result of [`OffsetCheck`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Calibration {
    Offset(i64),
    /// Fewer than 2 pid pairs in one `getdents64` batch.
    TooFew,
    Mismatch,
}

/// Checks a `/proc` listing for `d_off(pid entry) == next listed tgid + offset`.
///
/// In one `getdents64` call, the `d_off` of an entry is the directory position of the next entry
/// (`filldir64`), and `proc_pid_readdir` (fs/proc/base.c) puts tgid `p` at `p + TGID_OFFSET`
/// (258 since Linux 3.17). Only pairs inside one call are compared: between two calls a pid can
/// exit, and the next call then starts at a later pid.
#[derive(Debug, Default)]
struct OffsetCheck {
    /// The previous pid entry of this batch and its `d_off`.
    prev: Option<(u32, i64)>,
    offset: Option<i64>,
    pairs: u32,
    mismatch: bool,
    /// The first pair of consecutive listed tgids `(a, b)` with `b > a + 1`.
    gap: Option<(u32, u32)>,
}

impl OffsetCheck {
    fn entry(&mut self, pid: u32, d_off: i64, batch_start: bool) {
        if batch_start {
            self.prev = None;
        }
        if let Some((a, a_off)) = self.prev {
            if pid <= a {
                self.mismatch = true;
            }
            let k = a_off - i64::from(pid);
            match self.offset {
                None => self.offset = Some(k),
                Some(k0) if k0 != k => self.mismatch = true,
                Some(_) => {}
            }
            self.pairs += 1;
            if self.gap.is_none() && pid > a.saturating_add(1) {
                self.gap = Some((a, pid));
            }
        }
        self.prev = Some((pid, d_off));
    }

    fn non_pid(&mut self) {
        self.prev = None;
    }

    fn result(&self) -> Calibration {
        match self.offset {
            _ if self.mismatch => Calibration::Mismatch,
            Some(k) if self.pairs >= 2 && k > 0 => Calibration::Offset(k),
            Some(_) if self.pairs >= 2 => Calibration::Mismatch,
            _ => Calibration::TooFew,
        }
    }
}

/// Checks a listing from pid `first` with a calibrated `offset`: only pids, ascending, from
/// `first` up, and the `d_off` encoding unchanged.
struct SeekCheck {
    first: u32,
    offset: i64,
    last: Option<u32>,
    pairs: OffsetCheck,
}

impl SeekCheck {
    fn new(first: u32, offset: i64) -> Self {
        Self {
            first,
            offset,
            last: None,
            pairs: OffsetCheck::default(),
        }
    }

    /// Check one listed entry; false when the listing does not follow the encoding.
    fn entry(&mut self, pid: Option<u32>, d_off: i64, batch_start: bool) -> bool {
        let Some(pid) = pid else {
            return false;
        };
        if pid < self.first || self.last.is_some_and(|l| pid <= l) {
            return false;
        }
        self.last = Some(pid);
        self.pairs.entry(pid, d_off, batch_start);
        !self.pairs.mismatch && self.pairs.offset.is_none_or(|k| k == self.offset)
    }
}

/// Source of `/proc` directory entries: the real directory, or a fake one in tests.
trait DirEntries {
    /// Seek to position `pos`, then call `f(name, d_off, batch_start)` for each entry until it
    /// returns false or the end, with `getdents64` calls of at most `max_bytes`. Returns false on
    /// an error.
    fn list(
        &mut self,
        pos: i64,
        max_bytes: usize,
        f: &mut dyn FnMut(&[u8], i64, bool) -> bool,
    ) -> bool;
}

/// The `/proc` directory open as `fd`, read into `buf`.
#[cfg(target_os = "linux")]
struct ProcDirEntries<'a> {
    fd: i32,
    buf: &'a mut [u8],
}

#[cfg(target_os = "linux")]
impl DirEntries for ProcDirEntries<'_> {
    fn list(
        &mut self,
        pos: i64,
        max_bytes: usize,
        f: &mut dyn FnMut(&[u8], i64, bool) -> bool,
    ) -> bool {
        // SAFETY: lseek on an open descriptor has no memory preconditions.
        if unsafe { libc::lseek(self.fd, pos as libc::off_t, libc::SEEK_SET) } < 0 {
            return false;
        }
        let n = self.buf.len().min(max_bytes.max(256));
        for_each_dirent(self.fd, &mut self.buf[..n], f)
    }
}

/// New-pid discovery for `--proc` without listing all of `/proc` each tick (X30).
///
/// Until the pid counter wraps at `pid_max`, the kernel hands out pids above the last pid of
/// `/proc/loadavg`. So a tick lists nothing while the last pid is unchanged; while it grows, a tick
/// lists the pids handed out since the listing before the previous one (a seek to the calibrated
/// position of the first one): the overlap of one listing lists again a pid that was allocated
/// but not yet in the `/proc` readdir during the previous listing (the kernel's
/// alloc_pid-to-attach_pid gap). All of `/proc` is listed after a wrap, every
/// [`TRACK_FULL_RELIST`], while the last pid is unknown, and while the seek is not calibrated.
/// Exits: a tracked pid is read each tick (its `stat` fails at exit); the other known pids that
/// exited are dropped at the next full listing. A known pid in the [`ReuseWindow`] is reported
/// as possibly reused.
///
/// Bounds: a pid in that gap during a listing is found at the next pid allocation or the next
/// full listing (15 s), as with the X06 gate; a pid made with `clone3` `set_tid` below the last
/// pid is found at the next full listing.
#[derive(Debug)]
struct PidListing {
    seek: PidSeek,
    /// `/proc` shows the pid namespace of this process (`/proc/self` is our pid), so the last
    /// pid counts the pids that `/proc` lists. When false, every tick lists all of `/proc`.
    same_ns: bool,
    /// The last pid read before the previous listing that did not fail.
    cursor: Option<u32>,
    /// The cursor before that listing (0 when unknown or before a wrap): a partial listing
    /// starts above it.
    floor: u32,
    last_full: Option<Instant>,
}

impl PidListing {
    fn new(same_ns: bool) -> Self {
        Self {
            seek: PidSeek::Unknown,
            same_ns,
            cursor: None,
            floor: 0,
            last_full: None,
        }
    }

    /// The known pids were dropped: the next listing lists all of `/proc`.
    fn reset(&mut self) {
        self.cursor = None;
        self.floor = 0;
        self.last_full = None;
    }

    fn plan(&self, last_pid: Option<u32>, now: Instant) -> ListPlan {
        let (true, Some(last), Some(cursor), Some(full_at)) =
            (self.same_ns, last_pid, self.cursor, self.last_full)
        else {
            return ListPlan::Full;
        };
        if now.duration_since(full_at) >= TRACK_FULL_RELIST || last < cursor {
            ListPlan::Full
        } else if last == cursor {
            ListPlan::Skip
        } else if matches!(self.seek, PidSeek::Offset(_)) {
            ListPlan::From(self.floor.min(cursor) + 1)
        } else {
            ListPlan::Full
        }
    }

    /// A listing done after reading `last_pid`.
    fn advance(&mut self, last_pid: Option<u32>) {
        self.floor = match (self.cursor, last_pid) {
            (Some(c), Some(l)) if c <= l => c,
            _ => 0,
        };
        self.cursor = last_pid;
    }

    /// List the pids for this tick: `on_pid(pid, maybe_reused)` for each listed pid.
    fn list(
        &mut self,
        last_pid: Option<u32>,
        now: Instant,
        dir: &mut impl DirEntries,
        mut on_pid: impl FnMut(u32, bool),
    ) -> Listed {
        let window = ReuseWindow::new(self.cursor, last_pid);
        match self.plan(last_pid, now) {
            ListPlan::Skip => {
                let _s = prof::section("proc.list.skip");
                return Listed::Skipped;
            }
            ListPlan::From(first) => {
                let _s = prof::section("proc.list.partial");
                let PidSeek::Offset(offset) = self.seek else {
                    unreachable!("a partial listing needs a calibrated seek");
                };
                let mut check = SeekCheck::new(first, offset);
                let mut good = true;
                let ok = dir.list(
                    i64::from(first) + offset,
                    usize::MAX,
                    &mut |name, d_off, batch_start| {
                        let pid = parse_pid_name(name);
                        good = check.entry(pid, d_off, batch_start);
                        if let (true, Some(pid)) = (good, pid) {
                            on_pid(pid, window.contains(pid));
                        }
                        good
                    },
                );
                if !ok {
                    return Listed::Failed;
                }
                if good {
                    self.advance(last_pid);
                    return Listed::Partial;
                }
                // The listing did not follow the calibration: list all of /proc from now on.
                self.seek = PidSeek::Disabled;
            }
            ListPlan::Full => {}
        }
        let _s = prof::section("proc.list.full");
        let mut cal = OffsetCheck::default();
        let ok = dir.list(0, usize::MAX, &mut |name, d_off, batch_start| {
            match parse_pid_name(name) {
                Some(pid) => {
                    cal.entry(pid, d_off, batch_start);
                    on_pid(pid, window.contains(pid));
                }
                None => cal.non_pid(),
            }
            true
        });
        if !ok {
            return Listed::Failed;
        }
        self.advance(last_pid);
        self.last_full = Some(now);
        self.seek = match (self.seek, cal.result()) {
            (PidSeek::Disabled, _) | (_, Calibration::Mismatch) => PidSeek::Disabled,
            (PidSeek::Offset(k0), Calibration::Offset(k)) if k0 != k => PidSeek::Disabled,
            (seek @ PidSeek::Offset(_), _) | (seek @ PidSeek::Unknown, Calibration::TooFew) => seek,
            (PidSeek::Unknown, Calibration::Offset(k)) => {
                if probe_seek(dir, k, cal.gap) {
                    PidSeek::Offset(k)
                } else {
                    PidSeek::Unknown
                }
            }
        };
        Listed::Full
    }
}

/// Before the first use of a calibrated `offset`: a seek into the gap of two listed tgids `a < b`
/// (to `a + 1`) must list `b` first, or a pid in between that appeared since the listing.
fn probe_seek(dir: &mut impl DirEntries, offset: i64, gap: Option<(u32, u32)>) -> bool {
    let Some((a, b)) = gap else {
        return false;
    };
    let mut first = None;
    let ok = dir.list(i64::from(a) + 1 + offset, 256, &mut |name, _, _| {
        first = Some(parse_pid_name(name));
        false
    });
    ok && matches!(first, Some(Some(p)) if p > a && p <= b)
}

/// `/proc/self` is the pid of this process: `/proc` shows our pid namespace.
#[cfg(target_os = "linux")]
fn proc_is_own_pid_ns() -> bool {
    fs::read_link("/proc/self")
        .ok()
        .and_then(|p| p.to_str()?.parse::<u32>().ok())
        == Some(std::process::id())
}

/// Lowercase file name of a path, or of the whole string when it has none (argv[0] rule of
/// [`process_matches_patterns`]).
fn arg_basename_lower(s: &str) -> String {
    std::path::Path::new(s)
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| s.to_string())
        .to_lowercase()
}

/// Cheap superset of [`process_matches_patterns`]: comm, exe basename or argv[0] basename
/// contains a pattern. `patterns_lower` are lowercase.
#[cfg(target_os = "linux")]
fn pid_may_match(pid: u32, comm: &str, patterns_lower: &[String]) -> bool {
    let base = |s: &str| -> String {
        std::path::Path::new(s)
            .file_name()
            .map(|f| f.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    let exe = fs::read_link(format!("/proc/{}/exe", pid))
        .map(|p| base(&p.to_string_lossy()))
        .unwrap_or_default();
    let argv0 = fs::read(format!("/proc/{}/cmdline", pid))
        .ok()
        .and_then(|b| {
            b.split(|&c| c == 0)
                .next()
                .map(|a| base(&String::from_utf8_lossy(a)))
        })
        .unwrap_or_default();
    patterns_lower.iter().any(|pat| {
        (!comm.is_empty() && comm.contains(pat.as_str()))
            || (!exe.is_empty() && exe.contains(pat.as_str()))
            || (!argv0.is_empty() && argv0.contains(pat.as_str()))
    })
}

/// Refresh the processes that `--proc` can track.
///
/// A full sysinfo refresh reads every process and every thread (385 processes and 818 tasks on
/// an idle Ventuno Q desktop) on each tick. Here the pids are listed from `/proc`, name-checked
/// once (and again after [`TRACK_RECHECK`], except kernel threads), and only the candidates are
/// read: `stat` each tick, `statm` for the reported ones, exe and argv once.
/// [`process_matches_patterns`] makes the final decision, as before.
pub fn refresh_tracked_processes(sys: &mut System, patterns: &[String]) {
    #[cfg(target_os = "linux")]
    if is_default_sysfs_root() && !patterns.is_empty() {
        let mut guard = TRACK_SCAN.lock().unwrap_or_else(|e| e.into_inner());
        let scan = guard.get_or_insert_with(|| TrackScan {
            known: HashMap::new(),
            tracked: Vec::new(),
            generation: 0,
            patterns: Vec::new(),
            patterns_lower: Vec::new(),
            matched: Vec::new(),
            dirent_buf: vec![0u8; 32 * 1024],
            // SAFETY: sysconf has no preconditions.
            page_size: u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096),
            direct: true,
            listing: PidListing::new(proc_is_own_pid_ns()),
        });
        refresh_tracked_direct(scan, patterns);
        return;
    }
    #[cfg(target_os = "linux")]
    if let Some(scan) = TRACK_SCAN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
    {
        scan.direct = false;
    }
    sys.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        tracked_refresh_kind(),
    );
}

#[cfg(target_os = "linux")]
fn refresh_tracked_direct(scan: &mut TrackScan, patterns: &[String]) {
    use std::os::unix::io::AsRawFd;
    scan.direct = true;
    if scan.patterns != patterns {
        scan.patterns = patterns.to_vec();
        scan.patterns_lower = patterns.iter().map(|p| p.to_lowercase()).collect();
        scan.known.clear();
        scan.tracked.clear();
        scan.listing.reset();
    }
    let Ok(proc_dir) = fs::File::open("/proc") else {
        scan.known.clear();
        scan.tracked.clear();
        scan.listing.reset();
        return;
    };
    let proc_fd = proc_dir.as_raw_fd();
    scan.generation = scan.generation.wrapping_add(1);
    let generation = scan.generation;

    let prefilter_section = prof::section("proc.prefilter");
    let me = std::process::id();
    let now = Instant::now();
    let last_pid = prof::time("proc.lastpid", crate::proc_scan::read_last_pid);
    let TrackScan {
        known,
        patterns_lower,
        matched,
        dirent_buf,
        listing,
        ..
    } = scan;
    matched.clear();
    let mut comm_buf = [0u8; 64];
    let mut stat_buf = [0u8; 1024];
    let mut spill = Vec::new();
    let mut dir = ProcDirEntries {
        fd: proc_fd,
        buf: dirent_buf,
    };
    let listed = listing.list(last_pid, now, &mut dir, |pid, maybe_reused| {
        match known.get_mut(&pid) {
            Some(k) => {
                k.seen = generation;
                if maybe_reused {
                    // An exited pid stays known until the next full listing: check that the pid
                    // is still the process that was name-checked.
                    if let Some(id) = stat_identity(proc_fd, pid, &mut stat_buf, &mut spill) {
                        if id.1 != k.kthread || id.2 != k.start_time {
                            *k = new_known_pid(pid, Some(id), me, patterns_lower, now, generation);
                        }
                    }
                }
            }
            None => {
                // First sight: `stat` gives comm, the kernel-thread flag and the start time.
                let identity = stat_identity(proc_fd, pid, &mut stat_buf, &mut spill);
                known.insert(
                    pid,
                    new_known_pid(pid, identity, me, patterns_lower, now, generation),
                );
            }
        }
    });
    if listed == Listed::Full {
        known.retain(|_, k| k.seen == generation);
    }
    let recheck_section = prof::section("proc.recheck");
    for (&pid, k) in known.iter_mut() {
        if k.kthread {
            if now.duration_since(k.checked) >= TRACK_KTHREAD_RECHECK {
                match stat_identity(proc_fd, pid, &mut stat_buf, &mut spill) {
                    // No longer a kernel thread, or another start time: the pid was reused, so
                    // check it as a new process.
                    Some(id) if !id.1 || id.2 != k.start_time => {
                        *k = new_known_pid(pid, Some(id), me, patterns_lower, now, generation);
                    }
                    Some((comm, _, _)) => {
                        if comm != k.comm {
                            k.may_match = pid != me && kthread_may_match(&comm, patterns_lower);
                            k.comm = comm;
                        }
                        k.checked = now;
                    }
                    None => k.checked = now,
                }
            }
        } else if now.duration_since(k.checked) >= TRACK_RECHECK {
            let comm = read_comm_lower_at_buf(proc_fd, pid, &mut comm_buf);
            if comm.as_ref() != k.comm {
                k.may_match = pid != me && pid_may_match(pid, comm.as_ref(), patterns_lower);
                k.comm.clear();
                k.comm.push_str(comm.as_ref());
            }
            k.checked = now;
        }
        if k.may_match {
            matched.push(pid);
        }
    }
    // In pid order, as the full listing gave them before X30.
    matched.sort_unstable();
    drop(recheck_section);
    drop(prefilter_section);

    let _s = prof::section("proc.read");
    if listed == Listed::Failed {
        // Keep what is tracked when /proc could not be listed in full.
        for t in scan.tracked.iter() {
            if !scan.matched.contains(&t.pid) {
                scan.matched.push(t.pid);
            }
        }
    }
    let TrackScan {
        tracked,
        matched,
        patterns,
        page_size,
        ..
    } = scan;
    // statm is 7 numbers of at most 20 digits: it always fits.
    let mut statm_buf = [0u8; 256];
    for &pid in matched.iter() {
        let Some(bytes) = read_pid_file(proc_fd, pid, "stat", &mut stat_buf, &mut spill) else {
            continue;
        };
        let Some(st) = parse_pid_stat(bytes) else {
            continue;
        };
        let idx = match tracked.iter().position(|t| t.pid == pid) {
            Some(i) if tracked[i].start_time == st.start_time => {
                let t = &mut tracked[i];
                // sysinfo `set_time`: the previous sample becomes the old one.
                t.old_utime = t.utime;
                t.old_stime = t.stime;
                t.utime = st.utime;
                t.stime = st.stime;
                t.num_threads = st.num_threads;
                let mut changed = false;
                if t.exe_lower.is_none() {
                    t.exe_lower = read_exe_lower(pid);
                    changed |= t.exe_lower.is_some();
                }
                if !t.has_cmd {
                    read_cmd_into(pid, t);
                    changed |= t.has_cmd;
                }
                if changed {
                    t.reported = tracked_matches(t, patterns, me);
                }
                i
            }
            found => {
                let mut t = TrackedProc {
                    pid,
                    start_time: st.start_time,
                    name: String::from_utf8_lossy(&bytes[st.comm.clone()]).into_owned(),
                    exe_lower: read_exe_lower(pid),
                    cmdline: String::new(),
                    argv0_lower: String::new(),
                    has_cmd: false,
                    is_thread: is_secondary_thread(pid),
                    reported: false,
                    // A new process has no previous sample: CPU 0 until the next tick.
                    utime: st.utime,
                    stime: st.stime,
                    old_utime: 0,
                    old_stime: 0,
                    num_threads: st.num_threads,
                    rss_bytes: 0,
                    seen: generation,
                    placement: None,
                };
                read_cmd_into(pid, &mut t);
                t.reported = tracked_matches(&t, patterns, me);
                match found {
                    Some(i) => {
                        tracked[i] = t;
                        i
                    }
                    None => {
                        tracked.push(t);
                        tracked.len() - 1
                    }
                }
            }
        };
        let rss_pages_stat = st.rss_pages;
        let t = &mut tracked[idx];
        t.seen = generation;
        if t.reported {
            let mut rel = [0u8; 32];
            let rel = pid_rel_path(pid, b"statm", &mut rel);
            let resident = crate::proc_scan::read_file_at_stack(proc_fd, rel, &mut statm_buf)
                .and_then(parse_statm_resident)
                .unwrap_or(rss_pages_stat);
            t.rss_bytes = resident.saturating_mul(*page_size);
        }
    }
    tracked.retain(|t| t.seen == generation);
}

/// Lowercase file name of `/proc/<pid>/exe`, without the ` (deleted)` suffix (as sysinfo).
#[cfg(target_os = "linux")]
fn read_exe_lower(pid: u32) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;
    let mut exe = fs::read_link(format!("/proc/{}/exe", pid)).ok()?;
    let trimmed = exe.file_name().and_then(|f| {
        f.as_bytes()
            .strip_suffix(b" (deleted)")
            .map(|b| std::ffi::OsStr::from_bytes(b).to_os_string())
    });
    if let Some(name) = trimmed {
        exe.set_file_name(name);
    }
    Some(
        exe.file_name()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default(),
    )
}

/// Read `/proc/<pid>/cmdline` into `t` with sysinfo's splitting: arguments are separated by
/// NUL, trimmed, and empty ones dropped.
#[cfg(target_os = "linux")]
fn read_cmd_into(pid: u32, t: &mut TrackedProc) {
    let Ok(data) = fs::read(format!("/proc/{}/cmdline", pid)) else {
        return;
    };
    let mut first = true;
    t.cmdline.clear();
    for arg in data.split(|&b| b == 0) {
        let arg = arg.trim_ascii();
        if arg.is_empty() {
            continue;
        }
        let arg = String::from_utf8_lossy(arg);
        if first {
            t.argv0_lower = arg_basename_lower(&arg);
            first = false;
        } else {
            t.cmdline.push(' ');
        }
        t.cmdline.push_str(&arg);
    }
    t.has_cmd = !first;
}

#[cfg(target_os = "linux")]
fn tracked_matches(t: &TrackedProc, patterns: &[String], current_pid: u32) -> bool {
    t.pid != current_pid
        && names_match_patterns(
            &t.name,
            t.exe_lower.as_deref().unwrap_or(""),
            &t.argv0_lower,
            patterns,
        )
        && !t.is_thread
}

/// The name test of [`process_matches_patterns`] on extracted fields: `name` (comm),
/// `exe_lower` (lowercase exe file name) and `argv0_lower` (lowercase argv[0] file name).
fn names_match_patterns(
    name: &str,
    exe_lower: &str,
    argv0_lower: &str,
    patterns: &[String],
) -> bool {
    let name_lower = name.to_lowercase();

    if name_lower == "sudo"
        || name_lower == "timeout"
        || name_lower == "ventop-ai"
        || name_lower == "grep"
    {
        return false;
    }

    // Check if this process is an interactive or script shell (bash, sh, zsh, etc.)
    let is_shell = name_lower == "bash"
        || name_lower == "sh"
        || name_lower == "dash"
        || name_lower == "zsh"
        || exe_lower == "bash";

    patterns.iter().any(|pat| {
        let pat_lower = pat.to_lowercase();

        // Unless the user explicitly asked to track "bash" or "sh", do not match shells
        if is_shell && pat_lower != "bash" && pat_lower != "sh" && pat_lower != "zsh" {
            return false;
        }

        name_lower.contains(&pat_lower)
            || exe_lower.contains(&pat_lower)
            || argv0_lower.contains(&pat_lower)
    })
}

pub fn process_matches_patterns(process: &Process, patterns: &[String], current_pid: u32) -> bool {
    let pid_u32 = process.pid().as_u32();

    if pid_u32 == current_pid {
        return false;
    }

    let name = process.name().to_string_lossy();
    let exe_lower = process
        .exe()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    // Basename of the first cmdline token (argv[0])
    let first_cmd = process
        .cmd()
        .first()
        .map(|arg| arg_basename_lower(&arg.to_string_lossy()))
        .unwrap_or_default();

    // Reading /proc/<pid>/status is the expensive check: do it only for name matches.
    names_match_patterns(&name, &exe_lower, &first_cmd, patterns) && !is_secondary_thread(pid_u32)
}

/// Order of tracked processes: highest CPU first, then largest RSS, then lowest pid.
///
/// The tie-breaks matter on an idle board, where every match is at 0 % CPU: without them the
/// order (and the process the `--summary` report names) followed `HashMap` iteration order,
/// which changes from run to run.
pub fn busiest_first(a: &ProcessAffinityProfile, b: &ProcessAffinityProfile) -> std::cmp::Ordering {
    b.cpu_pct
        .total_cmp(&a.cpu_pct)
        .then(b.rss_bytes.cmp(&a.rss_bytes))
        .then(a.pid.cmp(&b.pid))
}

/// sysinfo's process CPU usage: utime + stime delta over the CPU time of one core in the same
/// window (the `/proc/stat` total delta over the number of CPUs), capped at `ncpus * 100`, and
/// 0 until the process has a previous sample.
fn sysinfo_cpu_usage(
    utime: u64,
    stime: u64,
    old_utime: u64,
    old_stime: u64,
    cpu_total_ticks: Option<(u64, u64)>,
    ncpus: usize,
) -> f32 {
    let Some((old_total, new_total)) = cpu_total_ticks else {
        return 0.0;
    };
    if ncpus == 0 || (old_utime == 0 && old_stime == 0) {
        return 0.0;
    }
    let total_time = if old_total > new_total {
        1
    } else {
        new_total - old_total
    };
    let total_time = total_time as f32 / ncpus as f32;
    (utime
        .saturating_sub(old_utime)
        .saturating_add(stime.saturating_sub(old_stime)) as f32
        / total_time
        * 100.)
        .min(ncpus as f32 * 100.)
}

/// One tracked-process record from its CPU %, RSS and thread placement.
#[allow(clippy::too_many_arguments)]
fn affinity_profile(
    pid: u32,
    name: String,
    cmdline: String,
    total_cpu: f32,
    rss_bytes: u64,
    placement: (
        Vec<ThreadPlacement>,
        HashMap<String, usize>,
        usize,
        usize,
        u64,
        u64,
    ),
    include_threads: bool,
) -> ProcessAffinityProfile {
    let (threads, core_distribution, little_cores_count, big_cores_count, little_ticks, big_ticks) =
        placement;
    let total_threads = little_cores_count + big_cores_count;
    let thread_count = if total_threads > 0 { total_threads } else { 1 };
    let rss_mb = rss_bytes / (1024 * 1024);

    let total_ticks = little_ticks + big_ticks;
    let (big_ratio, little_ratio) = if total_ticks > 0 {
        (
            big_ticks as f32 / total_ticks as f32,
            little_ticks as f32 / total_ticks as f32,
        )
    } else if big_cores_count + little_cores_count > 0 {
        let total = (big_cores_count + little_cores_count) as f32;
        (
            big_cores_count as f32 / total,
            little_cores_count as f32 / total,
        )
    } else {
        (0.0, 0.0)
    };
    let big_cores_cpu_pct = ((total_cpu * big_ratio) * 10.0).round() / 10.0;
    let little_cores_cpu_pct = ((total_cpu * little_ratio) * 10.0).round() / 10.0;

    let stored_threads = if include_threads { threads } else { Vec::new() };

    ProcessAffinityProfile {
        pid,
        name,
        cmdline,
        cpu_pct: total_cpu,
        big_cores_cpu_pct,
        little_cores_cpu_pct,
        rss_bytes,
        rss_mb,
        thread_count,
        little_cores_count,
        big_cores_count,
        core_distribution,
        threads: stored_threads,
    }
}

/// Tracked processes with their CPU and thread placement.
///
/// `cpu_total_ticks` is the `/proc/stat` total (all CPU time fields) at the previous and the
/// current snapshot; with the `/proc` fast path the CPU % of a process is its utime + stime
/// delta over that window, as sysinfo computes it from its own CPU refresh; `ncpus` is the
/// number of cores in that `/proc/stat` sample (sysinfo's `cpus().len()`).
pub fn get_tracked_processes_with_predicate_opts<F>(
    sys: &System,
    patterns: &[String],
    is_big_core: F,
    include_threads: bool,
    cpu_total_ticks: Option<(u64, u64)>,
    ncpus: usize,
) -> Vec<ProcessAffinityProfile>
where
    F: Fn(u32) -> bool + Copy,
{
    if patterns.is_empty() {
        return Vec::new();
    }

    #[cfg(target_os = "linux")]
    {
        let mut guard = TRACK_SCAN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(scan) = guard.as_mut().filter(|s| s.direct) {
            let mut profiles =
                tracked_profiles_direct(scan, ncpus, cpu_total_ticks, is_big_core, include_threads);
            profiles.sort_by(busiest_first);
            return profiles;
        }
    }
    let _ = (cpu_total_ticks, ncpus);

    let mut profiles = Vec::new();
    let current_pid = std::process::id();

    for (pid, process) in sys.processes() {
        if process_matches_patterns(process, patterns, current_pid) {
            let pid_u32 = pid.as_u32();
            let name = process.name().to_string_lossy().to_string();
            let cmdline = process
                .cmd()
                .iter()
                .map(|s| s.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ");
            let placement = prof::time("proc.threads", || {
                get_process_threads_placement_with_predicate_opts(
                    pid_u32,
                    is_big_core,
                    include_threads,
                )
            });
            profiles.push(affinity_profile(
                pid_u32,
                name,
                cmdline,
                process.cpu_usage(),
                process.memory(),
                placement,
                include_threads,
            ));
        }
    }

    profiles.sort_by(busiest_first);
    profiles
}

#[cfg(target_os = "linux")]
fn tracked_profiles_direct<F>(
    scan: &mut TrackScan,
    ncpus: usize,
    cpu_total_ticks: Option<(u64, u64)>,
    is_big_core: F,
    include_threads: bool,
) -> Vec<ProcessAffinityProfile>
where
    F: Fn(u32) -> bool + Copy,
{
    let now = Instant::now();
    let mut profiles = Vec::new();
    for t in scan.tracked.iter_mut().filter(|t| t.reported) {
        let cpu_ticks = t.utime.saturating_add(t.stime);
        let cached = t.placement.as_ref().filter(|p| {
            !include_threads
                && p.cpu_ticks == cpu_ticks
                && p.num_threads == t.num_threads
                && now.duration_since(p.at) < TRACK_PLACEMENT_MAX_AGE
        });
        let placement = match cached {
            Some(p) => (
                Vec::new(),
                p.distribution.clone(),
                p.little_count,
                p.big_count,
                p.little_ticks,
                p.big_ticks,
            ),
            None => {
                let placement = prof::time("proc.threads", || {
                    get_process_threads_placement_with_predicate_opts(
                        t.pid,
                        is_big_core,
                        include_threads,
                    )
                });
                t.placement = (!include_threads).then(|| CachedPlacement {
                    cpu_ticks,
                    num_threads: t.num_threads,
                    at: now,
                    distribution: placement.1.clone(),
                    little_count: placement.2,
                    big_count: placement.3,
                    little_ticks: placement.4,
                    big_ticks: placement.5,
                });
                placement
            }
        };
        let total_cpu = sysinfo_cpu_usage(
            t.utime,
            t.stime,
            t.old_utime,
            t.old_stime,
            cpu_total_ticks,
            ncpus,
        );
        profiles.push(affinity_profile(
            t.pid,
            t.name.clone(),
            t.cmdline.clone(),
            total_cpu,
            t.rss_bytes,
            placement,
            include_threads,
        ));
    }
    profiles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_top_processes_survive_a_poisoned_user_cache() {
        crate::test_support::poison_mutex(&USER_CACHE);
        // Read users as the TUI does: without them get_process_user never takes the lock.
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::All,
            true,
            sysinfo::ProcessRefreshKind::nothing()
                .with_memory()
                .with_cmd(sysinfo::UpdateKind::OnlyIfNotSet)
                .with_user(sysinfo::UpdateKind::OnlyIfNotSet),
        );
        let top = get_top_processes(&sys, 5, ProcessSortMode::PidAsc);
        assert!(
            top.iter().any(|p| p.user != "-"),
            "no process with a resolved user: {top:?}"
        );
    }

    #[test]
    fn test_parse_stat_after_comm_standard() {
        let sample = "12345 (bash) S 1234 12345 12345 34816 12345 4194304 382 0 0 0 2 1 0 0 20 0 1 0 123456 1234567 123 18446744073709551615 0 0 0 0 0 0 0 2147483647 0 0 0 0 17 6 0 0 0 0 0 0 0 0 0 0 0 0 0";
        let fields = parse_stat_after_comm(sample).expect("should parse");
        assert_eq!(fields[0], "S");
        assert_eq!(fields[16], "0");
        assert_eq!(fields[36], "6");
    }

    #[test]
    fn test_parse_stat_after_comm_with_spaces_and_nested_parens() {
        let sample = "8812 (llama (worker) 0) R 8800 8812 8812 0 -1 4194304 50 0 0 0 150 20 0 0 10 -5 4 0 50000 90000 500 18446744073709551615 0 0 0 0 0 0 0 2147483647 0 0 0 0 17 5 0 0 0 0 0 0 0 0 0 0 0 0 0";
        let fields = parse_stat_after_comm(sample).expect("should parse");
        assert_eq!(fields[0], "R");
        assert_eq!(fields[16], "-5");
        assert_eq!(fields[36], "5");
    }

    #[test]
    fn test_parse_stat_after_comm_malformed() {
        assert!(parse_stat_after_comm("invalid string without parens").is_none());
        assert!(parse_stat_after_comm("").is_none());
    }

    #[test]
    fn test_parse_tgid_is_thread() {
        let status_main = "Name:\tllama-server\nUmask:\t0022\nState:\tS (sleeping)\nTgid:\t27719\nNgid:\t0\nPid:\t27719\n";
        assert!(!parse_tgid_is_thread(status_main, 27719));

        let status_thread = "Name:\tllama-server\nUmask:\t0022\nState:\tR (running)\nTgid:\t27719\nNgid:\t0\nPid:\t27899\n";
        assert!(parse_tgid_is_thread(status_thread, 27899));
    }

    #[test]
    fn test_is_ventuno_big_core() {
        assert!(is_ventuno_big_core(0));
        assert!(is_ventuno_big_core(1));
        assert!(is_ventuno_big_core(2));
        assert!(is_ventuno_big_core(3));
        assert!(!is_ventuno_big_core(4));
        assert!(!is_ventuno_big_core(5));
        assert!(!is_ventuno_big_core(6));
        assert!(!is_ventuno_big_core(7));
    }

    fn profile(pid: u32, name: &str, cpu_pct: f32, rss_mb: u64) -> ProcessAffinityProfile {
        ProcessAffinityProfile {
            pid,
            name: name.to_string(),
            cmdline: String::new(),
            cpu_pct,
            big_cores_cpu_pct: 0.0,
            little_cores_cpu_pct: 0.0,
            rss_bytes: rss_mb * 1024 * 1024,
            rss_mb,
            thread_count: 1,
            little_cores_count: 0,
            big_cores_count: 0,
            core_distribution: HashMap::new(),
            threads: Vec::new(),
        }
    }

    #[test]
    fn test_busiest_first_breaks_ties_by_rss_then_pid() {
        let names = |mut v: Vec<ProcessAffinityProfile>| {
            v.sort_by(busiest_first);
            v.into_iter().map(|p| p.name).collect::<Vec<_>>()
        };
        // Idle: both at 0 %, in either input order the larger process comes first.
        let shell = profile(2535, "gnome-shell", 0.0, 264);
        let cal = profile(2897, "gnome-shell-cal", 0.0, 20);
        assert_eq!(
            names(vec![cal.clone(), shell.clone()]),
            ["gnome-shell", "gnome-shell-cal"]
        );
        assert_eq!(
            names(vec![shell.clone(), cal.clone()]),
            ["gnome-shell", "gnome-shell-cal"]
        );
        // CPU decides first.
        let busy_cal = profile(2897, "gnome-shell-cal", 0.5, 20);
        assert_eq!(
            names(vec![shell.clone(), busy_cal]),
            ["gnome-shell-cal", "gnome-shell"]
        );
        // Same CPU and RSS: lower pid first.
        let a = profile(10, "a", 1.0, 5);
        let b = profile(9, "b", 1.0, 5);
        assert_eq!(names(vec![a, b]), ["b", "a"]);
    }

    #[test]
    fn test_process_affinity_profile_skips_empty_threads() {
        let profile_no_threads = ProcessAffinityProfile {
            pid: 1234,
            name: "GemmaTeacher".to_string(),
            cmdline: "/opt/GemmaTeacher".to_string(),
            cpu_pct: 66.5,
            big_cores_cpu_pct: 35.0,
            little_cores_cpu_pct: 31.5,
            rss_bytes: 1024 * 1024 * 50,
            rss_mb: 50,
            thread_count: 89,
            little_cores_count: 42,
            big_cores_count: 47,
            core_distribution: HashMap::new(),
            threads: Vec::new(),
        };

        let json = serde_json::to_string(&profile_no_threads).unwrap();
        assert!(!json.contains("\"threads\":"));
        assert!(json.contains("\"thread_count\":89"));
        assert!(json.contains("\"big_cores_count\":47"));
    }

    #[test]
    fn test_parse_pid_stat_fields() {
        let sample = b"8812 (llama (worker) 0) R 8800 8812 8812 0 -1 4194304 50 0 0 0 150 20 0 0 10 -5 8 0 50000 90000 500 18446744073709551615 0 0";
        let st = parse_pid_stat(sample).unwrap();
        assert_eq!(&sample[st.comm.clone()], b"llama (worker) 0");
        assert_eq!(st.flags, 4194304);
        assert_eq!((st.utime, st.stime), (150, 20));
        assert_eq!(st.num_threads, 8);
        assert_eq!(st.start_time, 50000);
        assert_eq!(st.rss_pages, 500);

        let kworker = b"77 (kworker/u16:3-events_unbound) I 2 0 0 0 -1 69238880 0 0 0 0 0 31 0 0 20 0 1 0 290 0 0 18446744073709551615 0";
        let st = parse_pid_stat(kworker).unwrap();
        assert_eq!(&kworker[st.comm.clone()], b"kworker/u16:3-events_unbound");
        assert_ne!(st.flags & PF_KTHREAD, 0);

        assert!(parse_pid_stat(b"12 (short) S 1 2 3").is_none());
        assert!(parse_pid_stat(b"no parens at all").is_none());
    }

    #[test]
    fn test_parse_statm_resident() {
        assert_eq!(
            parse_statm_resident(b"98822 65324 9184 3 0 28117 0\n"),
            Some(65324)
        );
        assert_eq!(parse_statm_resident(b"1 2\n"), Some(2));
        assert_eq!(parse_statm_resident(b"1"), None);
        assert_eq!(parse_statm_resident(b"1 x 3"), None);
    }

    #[test]
    fn test_lower_trimmed() {
        let mut a = *b" Gnome-Shell\n";
        assert_eq!(lower_trimmed(&mut a), "gnome-shell");
        let mut b = b"\xffWorker ".to_vec();
        assert_eq!(lower_trimmed(&mut b), "\u{FFFD}worker");
    }

    #[test]
    fn test_core_usage_follows_sysinfo_rules() {
        let stat = |cpu0: &str, cpu1: &str| {
            format!("cpu  1 2 3 4 5 6 7 8 0 0\ncpu0 {cpu0}\ncpu1 {cpu1}\nintr 99 1 2\nctxt 5\n")
        };
        let mut cores = Vec::new();
        update_core_usage(
            &mut cores,
            stat("100 10 50 1000 20 5 5 0 0 0", "200 0 0 800 0 0 0 0 50 0").as_bytes(),
        );
        assert_eq!(cores.len(), 2, "rows stop at the first non-cpu line");
        assert!(
            cores.iter().all(|c| c.percent == 0.0),
            "0 until a second sample"
        );

        update_core_usage(
            &mut cores,
            stat("160 10 70 1100 30 10 5 2 0 0", "300 0 0 850 0 0 0 0 100 0").as_bytes(),
        );
        // cpu0: busy = user 60 + system/irq/softirq 25 + steal 2 = 87 of 197 (idle + iowait 110).
        assert!((cores[0].percent - 87.0 / 197.0 * 100.0).abs() < 1e-4);
        // cpu1: guest (50) is counted once although the kernel also counts it in user.
        assert!((cores[1].percent - 100.0 / 150.0 * 100.0).abs() < 1e-4);

        // A later read with fewer rows updates the rows it has; a bad aggregate row updates none.
        update_core_usage(&mut cores, b"cpu  1\ncpu0 160 10 70 1100 30 10 5 2 0 0\n");
        assert_eq!(cores.len(), 2);
        assert_eq!(cores[0].percent, 0.0, "no time passed");
        assert!((cores[1].percent - 66.666_67).abs() < 1e-3);
        update_core_usage(&mut cores, b"intr 1\ncpu0 999 0 0 0 0 0 0 0 0 0\n");
        assert_eq!(cores[0].new.user, 160);
    }

    #[test]
    fn test_meminfo_follows_sysinfo_rules() {
        let mut m = MemInfo::default();
        m.update_from(
            b"MemTotal:       16000 kB\nMemFree:            1000 kB\nMemAvailable:    8000 kB\n\
              Buffers:          10 kB\nCached:           20 kB\nSwapCached:  7 kB\nShmem: 5 kB\n\
              SReclaimable:  3 kB\nSwapTotal:   4000 kB\nSwapFree:   1000 kB\nHugePages_Total:  0\n",
        );
        assert_eq!(m.total, 16000 * 1024);
        assert_eq!(m.free, 1000 * 1024);
        assert_eq!(m.available, 8000 * 1024);
        assert_eq!(m.used(), 8000 * 1024);
        assert_eq!(m.swap_total, 4000 * 1024);
        assert_eq!(m.used_swap(), 3000 * 1024);
        assert_eq!(m.page_cache, 20 * 1024, "Cached, not SwapCached");

        // A key missing from a later read keeps its value; no MemAvailable -> the old estimate.
        m.update_from(b"MemFree: 2000 kB\nBuffers: 10 kB\n");
        assert_eq!(m.total, 16000 * 1024);
        assert_eq!(m.available, (2000 + 10 + 20 + 3 - 5) * 1024);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn test_cpu_mem_sampler_matches_sysinfo_live() {
        // Real /proc: keep out of the tests that point VENTOP_SYSFS_ROOT at a fixture.
        let _env = crate::file_cache::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut ours = CpuMemSampler::default();
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        ours.refresh();
        assert_eq!(ours.ncpus(), sys.cpus().len());
        assert!(ours.cpu_stats().is_some_and(|s| s.total_ticks() > 0));

        // Memory: equal to sysinfo's when /proc/meminfo did not change between the reads.
        let fields = |total, free, avail, used, swap_total, swap_used| {
            [total, free, avail, used, swap_total, swap_used]
        };
        let mut matched = false;
        for _ in 0..50 {
            sys.refresh_memory();
            ours.refresh();
            let a = fields(
                sys.total_memory(),
                sys.free_memory(),
                sys.available_memory(),
                sys.used_memory(),
                sys.total_swap(),
                sys.used_swap(),
            );
            sys.refresh_memory();
            let b = fields(
                sys.total_memory(),
                sys.free_memory(),
                sys.available_memory(),
                sys.used_memory(),
                sys.total_swap(),
                sys.used_swap(),
            );
            let m = ours.memory();
            let o = fields(
                m.total,
                m.free,
                m.available,
                m.used(),
                m.swap_total,
                m.used_swap(),
            );
            assert_eq!(o[0], a[0], "total");
            assert_eq!(o[4], a[4], "swap total");
            if a == b {
                assert_eq!(o, a, "total, free, available, used, swap total, swap used");
                matched = true;
                break;
            }
        }
        assert!(matched, "/proc/meminfo changed between every pair of reads");
    }

    #[test]
    fn test_sysinfo_cpu_usage_formula() {
        // 8 CPUs, 800 ticks of /proc/stat total = 100 ticks per CPU; 25 ticks of process time.
        let w = Some((10_000, 10_800));
        assert_eq!(sysinfo_cpu_usage(115, 10, 100, 0, w, 8), 25.0);
        // No previous sample (new process) or no window: 0.
        assert_eq!(sysinfo_cpu_usage(115, 10, 0, 0, w, 8), 0.0);
        assert_eq!(sysinfo_cpu_usage(115, 10, 100, 0, None, 8), 0.0);
        assert_eq!(sysinfo_cpu_usage(115, 10, 100, 0, w, 0), 0.0);
        // Capped at ncpus * 100; a backwards total counts as 1 tick.
        assert_eq!(sysinfo_cpu_usage(10_000, 0, 1, 0, w, 8), 800.0);
        assert_eq!(sysinfo_cpu_usage(101, 0, 100, 0, Some((5, 4)), 8), 800.0);
    }

    #[test]
    fn test_names_match_patterns_rules() {
        let pats = |p: &[&str]| p.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(names_match_patterns(
            "gnome-shell",
            "gnome-shell",
            "gnome-shell",
            &pats(&["Gnome-Shell"])
        ));
        assert!(names_match_patterns(
            "python3",
            "python3.12",
            "train.py",
            &pats(&["train"])
        ));
        // Shells only when asked for, and never sudo/timeout/ventop-ai/grep.
        assert!(!names_match_patterns(
            "bash",
            "bash",
            "bash",
            &pats(&["ba"])
        ));
        assert!(names_match_patterns(
            "bash",
            "bash",
            "bash",
            &pats(&["bash"])
        ));
        assert!(!names_match_patterns(
            "sudo",
            "sudo",
            "llama",
            &pats(&["llama"])
        ));
        assert_eq!(arg_basename_lower("/usr/bin/Llama-Server"), "llama-server");
        assert_eq!(arg_basename_lower("/"), "/");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn test_read_pid_file_spills_large_files_and_stat_identity() {
        use std::os::unix::io::AsRawFd;
        let proc_dir = fs::File::open("/proc").unwrap();
        let pid = std::process::id();
        let whole = fs::read(format!("/proc/{}/stat", pid)).unwrap();
        // A buffer smaller than the file: the whole file comes from the spill.
        let mut small = [0u8; 8];
        let mut spill = Vec::new();
        let got = read_pid_file(proc_dir.as_raw_fd(), pid, "stat", &mut small, &mut spill)
            .unwrap()
            .to_vec();
        assert_eq!(
            got.split(|&b| b == b')').next(),
            whole.split(|&b| b == b')').next()
        );
        let (comm, kthread, start_time) =
            stat_identity(proc_dir.as_raw_fd(), pid, &mut small, &mut spill).unwrap();
        let comm_file = fs::read_to_string(format!("/proc/{}/comm", pid)).unwrap();
        assert_eq!(comm, comm_file.trim().to_lowercase());
        assert!(!kthread);
        assert!(start_time > 0);
        assert!(stat_identity(proc_dir.as_raw_fd(), u32::MAX, &mut small, &mut spill).is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn test_for_each_dirent_lists_all_entries() {
        use std::os::unix::io::AsRawFd;
        let dir = std::env::temp_dir().join(format!("ventop-dirent-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for i in 0..300 {
            fs::write(dir.join(format!("{}", 100_000 + i)), b"").unwrap();
        }
        let d = fs::File::open(&dir).unwrap();
        // A small buffer forces several getdents64 calls.
        let mut buf = vec![0u8; 512];
        let mut names = Vec::new();
        let mut batches = 0;
        assert!(for_each_dirent(
            d.as_raw_fd(),
            &mut buf,
            |n, _, batch_start| {
                batches += usize::from(batch_start);
                names.push(String::from_utf8(n.to_vec()).unwrap());
                true
            }
        ));
        assert!(batches > 1);
        // Stops when the callback returns false.
        let mut first = 0;
        // SAFETY: rewind of an open directory descriptor.
        assert_eq!(unsafe { libc::lseek(d.as_raw_fd(), 0, libc::SEEK_SET) }, 0);
        assert!(for_each_dirent(d.as_raw_fd(), &mut buf, |_, _, _| {
            first += 1;
            false
        }));
        assert_eq!(first, 1);
        let _ = fs::remove_dir_all(&dir);
        names.retain(|n| n != "." && n != "..");
        names.sort();
        let expected: Vec<String> = (0..300).map(|i| format!("{}", 100_000 + i)).collect();
        assert_eq!(names, expected);
    }

    /// A `/proc` root directory as `proc_root_readdir` lists it: non-pid entries at positions
    /// below 256, `self` and `thread-self` at 256 and 257, tgid `p` at `p + offset`; the `d_off` of
    /// an entry is the position of the next one (the end is `PID_MAX_LIMIT + offset`).
    struct FakeProc {
        pids: std::collections::BTreeSet<u32>,
        offset: i64,
        /// Entries per getdents64 call.
        batch: usize,
        /// false: a seek is ignored and the listing starts at the beginning.
        honour_seek: bool,
        /// true: positions are entry indexes, not `pid + offset`.
        index_positions: bool,
        calls: usize,
    }

    impl FakeProc {
        fn new(pids: &[u32]) -> Self {
            Self {
                pids: pids.iter().copied().collect(),
                offset: 258,
                batch: 1000,
                honour_seek: true,
                index_positions: false,
                calls: 0,
            }
        }

        fn entries(&self) -> Vec<(String, i64)> {
            let mut e: Vec<(String, i64)> = [(".", 0), ("..", 1), ("cpuinfo", 2)]
                .iter()
                .map(|(n, p)| (n.to_string(), *p))
                .collect();
            e.push(("self".into(), 256));
            e.push(("thread-self".into(), 257));
            for (i, &p) in self.pids.iter().enumerate() {
                let pos = if self.index_positions {
                    300 + 7 * i as i64
                } else {
                    i64::from(p) + self.offset
                };
                e.push((p.to_string(), pos));
            }
            e
        }
    }

    impl DirEntries for FakeProc {
        fn list(
            &mut self,
            pos: i64,
            _max_bytes: usize,
            f: &mut dyn FnMut(&[u8], i64, bool) -> bool,
        ) -> bool {
            self.calls += 1;
            let pos = if self.honour_seek { pos } else { 0 };
            let e: Vec<(String, i64)> = self
                .entries()
                .into_iter()
                .filter(|(_, p)| *p >= pos)
                .collect();
            let end = 4_194_304 + self.offset;
            for (i, (name, _)) in e.iter().enumerate() {
                let d_off = e.get(i + 1).map_or(end, |n| n.1);
                if !f(name.as_bytes(), d_off, i % self.batch == 0) {
                    break;
                }
            }
            true
        }
    }

    fn full_check(fake: &mut FakeProc) -> OffsetCheck {
        let mut cal = OffsetCheck::default();
        fake.list(0, usize::MAX, &mut |name, d_off, batch_start| {
            match parse_pid_name(name) {
                Some(pid) => cal.entry(pid, d_off, batch_start),
                None => cal.non_pid(),
            }
            true
        });
        cal
    }

    #[test]
    fn test_offset_check_calibrates_from_d_off() {
        let pids = [1, 2, 3, 57, 300, 301, 1177, 1181, 105_882];
        let mut fake = FakeProc::new(&pids);
        let cal = full_check(&mut fake);
        assert_eq!(cal.result(), Calibration::Offset(258));
        assert_eq!(cal.gap, Some((3, 57)));
        // Pairs across getdents64 calls are not compared; the encoding is still found.
        fake.batch = 2;
        assert_eq!(full_check(&mut fake).result(), Calibration::Offset(258));
        fake.batch = 1;
        assert_eq!(full_check(&mut fake).result(), Calibration::TooFew);
        // Another constant also calibrates (an older kernel had 257).
        let mut fake = FakeProc::new(&pids);
        fake.offset = 257;
        assert_eq!(full_check(&mut fake).result(), Calibration::Offset(257));
        // Positions that are not pid + constant.
        let mut fake = FakeProc::new(&pids);
        fake.index_positions = true;
        assert_eq!(full_check(&mut fake).result(), Calibration::Mismatch);
        // Too few pids to tell.
        assert_eq!(
            full_check(&mut FakeProc::new(&[1, 2])).result(),
            Calibration::TooFew
        );
        // Pids out of order in one call.
        let mut cal = OffsetCheck::default();
        cal.entry(10, 278, true);
        cal.entry(9, 279, false);
        cal.entry(11, 300, false);
        assert_eq!(cal.result(), Calibration::Mismatch);
    }

    #[test]
    fn test_reuse_window() {
        let w = ReuseWindow::new(Some(100), Some(105));
        assert!(!w.contains(100) && w.contains(101) && w.contains(105) && !w.contains(106));
        let w = ReuseWindow::new(Some(4_000_000), Some(350));
        assert!(w.contains(300) && w.contains(350) && !w.contains(351));
        assert!(w.contains(4_000_001) && !w.contains(4_000_000));
        assert!(ReuseWindow::new(Some(100), None).contains(1));
        assert!(!ReuseWindow::new(None, Some(100)).contains(50));
        assert!(!ReuseWindow::new(Some(100), Some(100)).contains(100));
    }

    /// Drives [`PidListing`] as `refresh_tracked_direct` does, with the known pids as a set.
    struct ListSim {
        listing: PidListing,
        known: std::collections::BTreeSet<u32>,
        t0: Instant,
    }

    impl ListSim {
        fn new(same_ns: bool) -> Self {
            Self {
                listing: PidListing::new(same_ns),
                known: Default::default(),
                t0: Instant::now(),
            }
        }

        /// One tick at `secs`: what was done and the listed pids with their reuse flag.
        fn tick(
            &mut self,
            fake: &mut FakeProc,
            secs: u64,
            last: Option<u32>,
        ) -> (Listed, Vec<(u32, bool)>) {
            let mut seen = Vec::new();
            let now = self.t0 + Duration::from_secs(secs);
            let r = self
                .listing
                .list(last, now, fake, |pid, reused| seen.push((pid, reused)));
            if r == Listed::Full {
                self.known.clear();
            }
            self.known.extend(seen.iter().map(|s| s.0));
            (r, seen)
        }
    }

    fn pids_of(seen: &[(u32, bool)]) -> Vec<u32> {
        seen.iter().map(|s| s.0).collect()
    }

    fn reused_of(seen: &[(u32, bool)]) -> Vec<u32> {
        seen.iter().filter(|s| s.1).map(|s| s.0).collect()
    }

    #[test]
    fn test_pid_listing_skip_partial_relist_and_wrap() {
        let mut fake = FakeProc::new(&[1, 2, 50, 100, 200]);
        let mut sim = ListSim::new(true);
        // First tick: everything, calibrate (one listing, one probe).
        let (r, seen) = sim.tick(&mut fake, 0, Some(200));
        assert_eq!(r, Listed::Full);
        assert_eq!(pids_of(&seen), [1, 2, 50, 100, 200]);
        assert!(reused_of(&seen).is_empty());
        assert_eq!(sim.listing.seek, PidSeek::Offset(258));
        assert_eq!(fake.calls, 2);
        // No new pid: nothing is listed.
        assert_eq!(sim.tick(&mut fake, 1, Some(200)), (Listed::Skipped, vec![]));
        assert_eq!(fake.calls, 2);
        // A fork (201) and a thread (202, not a tgid). The first partial listing starts at pid 1:
        // the listing before the previous one had no last pid.
        fake.pids.insert(201);
        let (r, seen) = sim.tick(&mut fake, 2, Some(202));
        assert_eq!(
            (r, pids_of(&seen)),
            (Listed::Partial, vec![1, 2, 50, 100, 200, 201])
        );
        assert_eq!(reused_of(&seen), [201]);
        // An exit is not listed; the pid stays known until the next full listing.
        fake.pids.remove(&100);
        assert_eq!(sim.tick(&mut fake, 3, Some(202)).0, Listed::Skipped);
        assert!(sim.known.contains(&100));
        // From now on the pids after the last pid of the listing before the previous one.
        // A process found between reading the last pid and listing is listed again, and checked
        // as possibly reused when it is in the reuse window.
        fake.pids.insert(203);
        fake.pids.insert(204);
        let (_, seen) = sim.tick(&mut fake, 4, Some(203));
        assert_eq!(pids_of(&seen), [201, 203, 204]);
        assert_eq!(reused_of(&seen), [203]);
        fake.pids.insert(205);
        let (_, seen) = sim.tick(&mut fake, 5, Some(205));
        assert_eq!(pids_of(&seen), [203, 204, 205]);
        assert_eq!(reused_of(&seen), [204, 205]);
        // The pid counter wraps: 100 is handed out again (another process) and 120 is new.
        fake.pids.insert(100);
        fake.pids.insert(120);
        let (r, seen) = sim.tick(&mut fake, 6, Some(120));
        assert_eq!(r, Listed::Full);
        assert_eq!(
            pids_of(&seen),
            [1, 2, 50, 100, 120, 200, 201, 203, 204, 205]
        );
        // Every listed pid up to the new last pid may be another process now.
        assert_eq!(reused_of(&seen), [1, 2, 50, 100, 120]);
        // The first partial listing after a wrap starts at pid 1.
        fake.pids.insert(121);
        let (r, seen) = sim.tick(&mut fake, 7, Some(121));
        assert_eq!(r, Listed::Partial);
        assert_eq!(
            pids_of(&seen),
            [1, 2, 50, 100, 120, 121, 200, 201, 203, 204, 205]
        );
        assert_eq!(reused_of(&seen), [121]);
        // Then from 121: the old high pids come along.
        fake.pids.insert(122);
        let (_, seen) = sim.tick(&mut fake, 8, Some(122));
        assert_eq!(pids_of(&seen), [121, 122, 200, 201, 203, 204, 205]);
        assert_eq!(reused_of(&seen), [122]);
        // An exit is dropped by the full listing every TRACK_FULL_RELIST, even with no new pid.
        fake.pids.remove(&201);
        assert_eq!(sim.tick(&mut fake, 20, Some(122)).0, Listed::Skipped);
        assert!(sim.known.contains(&201));
        let (r, seen) = sim.tick(&mut fake, 21, Some(122));
        assert_eq!(r, Listed::Full);
        assert!(reused_of(&seen).is_empty());
        assert!(!sim.known.contains(&201));
        assert_eq!(sim.tick(&mut fake, 22, Some(122)).0, Listed::Skipped);
        // Pid 123 is allocated but not yet in the readdir during a listing: it is listed at the
        // next pid allocation (one listing of overlap), not only at the next full listing.
        let (_, seen) = sim.tick(&mut fake, 23, Some(123));
        assert_eq!(pids_of(&seen), [200, 203, 204, 205]);
        fake.pids.insert(123);
        assert_eq!(sim.tick(&mut fake, 24, Some(123)).0, Listed::Skipped);
        fake.pids.insert(124);
        let (r, seen) = sim.tick(&mut fake, 25, Some(124));
        assert_eq!(
            (r, pids_of(&seen)),
            (Listed::Partial, vec![123, 124, 200, 203, 204, 205])
        );
        assert_eq!(reused_of(&seen), [124]);
        // The calibration is checked again by each full listing.
        assert_eq!(sim.listing.seek, PidSeek::Offset(258));
    }

    #[test]
    fn test_pid_listing_unknown_last_pid_lists_all() {
        let mut fake = FakeProc::new(&[1, 2, 50, 100]);
        let mut sim = ListSim::new(true);
        assert_eq!(sim.tick(&mut fake, 0, None).0, Listed::Full);
        assert_eq!(sim.listing.cursor, None);
        let (r, seen) = sim.tick(&mut fake, 1, Some(100));
        assert_eq!(r, Listed::Full);
        assert!(reused_of(&seen).is_empty());
        assert_eq!(sim.tick(&mut fake, 2, Some(100)).0, Listed::Skipped);
        // The last pid cannot be read: list all, any known pid may be reused.
        let (r, seen) = sim.tick(&mut fake, 3, None);
        assert_eq!(r, Listed::Full);
        assert_eq!(reused_of(&seen), [1, 2, 50, 100]);
        // Another pid namespace in /proc: always list all.
        let mut sim = ListSim::new(false);
        for t in 0..3 {
            assert_eq!(sim.tick(&mut fake, t, Some(100)).0, Listed::Full);
        }
    }

    #[test]
    fn test_pid_listing_falls_back_to_full_listings() {
        // A seek that the directory ignores: the probe fails, so the seek is never used.
        let mut fake = FakeProc::new(&[1, 2, 50, 100]);
        fake.honour_seek = false;
        let mut sim = ListSim::new(true);
        assert_eq!(sim.tick(&mut fake, 0, Some(100)).0, Listed::Full);
        assert_eq!(sim.listing.seek, PidSeek::Unknown);
        fake.pids.insert(101);
        let (r, seen) = sim.tick(&mut fake, 1, Some(101));
        assert_eq!((r, pids_of(&seen).len()), (Listed::Full, 5));
        // The last-pid gate still skips.
        assert_eq!(sim.tick(&mut fake, 2, Some(101)).0, Listed::Skipped);

        // Calibrated, then a listing from a pid that does not follow the encoding: it is
        // replaced by a full listing in the same tick and the seek is not used again.
        let mut fake = FakeProc::new(&[1, 2, 50, 100]);
        let mut sim = ListSim::new(true);
        sim.tick(&mut fake, 0, Some(100));
        assert_eq!(sim.listing.seek, PidSeek::Offset(258));
        fake.honour_seek = false;
        fake.pids.insert(101);
        let (r, seen) = sim.tick(&mut fake, 1, Some(101));
        assert_eq!(r, Listed::Full);
        assert_eq!(pids_of(&seen), [1, 2, 50, 100, 101]);
        assert_eq!(sim.listing.seek, PidSeek::Disabled);
        fake.honour_seek = true;
        fake.pids.insert(102);
        assert_eq!(sim.tick(&mut fake, 2, Some(102)).0, Listed::Full);

        // A full listing with another encoding disables the seek.
        let mut fake = FakeProc::new(&[1, 2, 50, 100]);
        let mut sim = ListSim::new(true);
        sim.tick(&mut fake, 0, Some(100));
        fake.offset = 300;
        sim.tick(&mut fake, 20, Some(100));
        assert_eq!(sim.listing.seek, PidSeek::Disabled);
        // Positions that are not pid + constant: never calibrated.
        let mut fake = FakeProc::new(&[1, 2, 50, 100]);
        fake.index_positions = true;
        let mut sim = ListSim::new(true);
        sim.tick(&mut fake, 0, Some(100));
        assert_eq!(sim.listing.seek, PidSeek::Disabled);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn test_pid_listing_on_live_proc() {
        use std::os::unix::io::AsRawFd;
        assert!(proc_is_own_pid_ns());
        let proc_dir = fs::File::open("/proc").unwrap();
        let mut buf = vec![0u8; 32 * 1024];
        let mut dir = ProcDirEntries {
            fd: proc_dir.as_raw_fd(),
            buf: &mut buf,
        };
        let mut listing = PidListing::new(true);
        let t0 = Instant::now();
        let mut seen = Vec::new();
        let last = crate::proc_scan::read_last_pid();
        assert!(last.is_some());
        let r = listing.list(last, t0, &mut dir, |pid, _| seen.push(pid));
        assert_eq!(r, Listed::Full);
        assert!(seen.contains(&std::process::id()));
        assert!(
            matches!(listing.seek, PidSeek::Offset(_)),
            "{:?}",
            listing.seek
        );

        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn sleep");
        let mut seen = Vec::new();
        let last = crate::proc_scan::read_last_pid();
        let r = listing.list(last, t0 + Duration::from_secs(1), &mut dir, |pid, _| {
            seen.push(pid)
        });
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(r, Listed::Partial);
        assert!(
            seen.contains(&child.id()),
            "{} not in {:?}",
            child.id(),
            seen
        );
        assert!(seen.windows(2).all(|w| w[0] < w[1]));
        assert!(matches!(listing.seek, PidSeek::Offset(_)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn test_direct_tracking_matches_sysinfo_fields() {
        // The fast path needs the real /proc and sysfs root, and the shared file cache: keep out
        // of the tests that point VENTOP_SYSFS_ROOT at a fixture (they hold this lock).
        let _env = crate::file_cache::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn sleep");
        let pid = child.id();
        // Wait until the child has exec'd and finished loading (`comm` is "sleep" and its resident
        // pages stop changing): before that, the two reads below can see different RSS values.
        let statm = format!("/proc/{pid}/statm");
        let comm = format!("/proc/{pid}/comm");
        let mut last = String::new();
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(20));
            let now = fs::read_to_string(&statm).unwrap_or_default();
            let name = fs::read_to_string(&comm).unwrap_or_default();
            if name.trim() == "sleep" && !now.is_empty() && now == last {
                break;
            }
            last = now;
        }
        let pats = vec!["sleep".to_string()];
        let mut sys = System::new();
        refresh_tracked_processes(&mut sys, &pats);
        refresh_tracked_processes(&mut sys, &pats);
        let got = get_tracked_processes_with_predicate_opts(
            &sys,
            &pats,
            is_ventuno_big_core,
            false,
            Some((0, 800)),
            sys.cpus().len(),
        );
        let p = got.iter().find(|p| p.pid == pid).expect("child tracked");

        let mut reference = System::new();
        let spid = sysinfo::Pid::from_u32(pid);
        reference.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&[spid]),
            true,
            tracked_refresh_kind(),
        );
        let r = reference.process(spid).expect("sysinfo sees the child");
        assert_eq!(p.name, r.name().to_string_lossy());
        let r_cmd = r
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(p.cmdline, r_cmd);
        assert_eq!(p.rss_bytes, r.memory());
        assert!(process_matches_patterns(r, &pats, std::process::id()));
        assert_eq!(p.thread_count, 1);
        assert_eq!(p.cpu_pct, 0.0);

        child.kill().unwrap();
        child.wait().unwrap();
        refresh_tracked_processes(&mut sys, &pats);
        let got = get_tracked_processes_with_predicate_opts(
            &sys,
            &pats,
            is_ventuno_big_core,
            false,
            Some((800, 1600)),
            sys.cpus().len(),
        );
        assert!(
            got.iter().all(|p| p.pid != pid),
            "exited child still tracked"
        );
    }

    #[test]
    fn test_parse_stat_summary_and_task_stat_bytes_parity() {
        let samples = [
            b"12345 (bash) S 1234 12345 12345 34816 12345 4194304 382 0 0 0 2 1 0 0 20 0 4 0 123456 1234567 123 18446744073709551615 0 0 0 0 0 0 0 2147483647 0 0 0 0 17 6 0 0 0 0 0 0 0 0 0 0 0 0 0".as_slice(),
            b"8812 (llama (worker) 0) R 8800 8812 8812 0 -1 4194304 50 0 0 0 150 20 0 0 10 -5 8 0 50000 90000 500 18446744073709551615 0 0 0 0 0 0 0 2147483647 0 0 0 0 17 5 0 0 0 0 0 0 0 0 0 0 0 0 0".as_slice(),
        ];
        for bytes in samples {
            let s = std::str::from_utf8(bytes).unwrap();
            let fields = parse_stat_after_comm(s).unwrap();
            let exp_state = fields[0].chars().next().unwrap();
            let exp_nice: i32 = fields[16].parse().unwrap();
            let exp_threads: u32 = fields[17].parse().unwrap();
            let exp_utime: u64 = fields[11].parse().unwrap();
            let exp_stime: u64 = fields[12].parse().unwrap();
            let exp_core: u32 = fields[36].parse().unwrap();

            assert_eq!(
                parse_stat_summary(bytes),
                Some((exp_state, exp_nice, exp_threads, exp_core))
            );
            let (name, ticks, core) = parse_task_stat_bytes(bytes, true).unwrap();
            assert_eq!(ticks, exp_utime + exp_stime);
            assert_eq!(core, exp_core);
            assert!(name.is_some());
            assert_eq!(
                parse_task_stat_bytes(bytes, false),
                Some((None, ticks, core))
            );
        }

        // Non-UTF8 comm bytes, leading/trailing spaces, and u64::MAX saturation
        let non_utf8 = b"99 ( \xffworker ) S 1 99 99 0 -1 4194304 0 0 0 0 18446744073709551615 5 0 0 20 -3 2 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 17 3 0 0";
        assert_eq!(parse_stat_summary(non_utf8), Some(('S', -3, 2, 3)));
        let (name_u, ticks_u, core_u) = parse_task_stat_bytes(non_utf8, true).unwrap();
        assert_eq!(name_u.as_deref(), Some("\u{FFFD}worker"));
        assert_eq!(ticks_u, u64::MAX);
        assert_eq!(core_u, 3);
    }
}
