// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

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
pub fn parse_stat_after_comm(stat_content: &str) -> Option<Vec<&str>> {
    let rparen = stat_content.rfind(')')?;
    let rest = &stat_content[rparen + 1..];
    Some(rest.split_whitespace().collect())
}

fn get_process_user(process: &Process) -> String {
    if let Some(uid) = process.user_id() {
        let uid_num = **uid;

        let mut cache = USER_CACHE.lock().unwrap();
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
            edgetop_core::file_cache::read_cached_u64(&orig_path),
            edgetop_core::file_cache::read_cached_u64(&compr_path),
            edgetop_core::file_cache::read_cached_u64(&mem_used_path),
            edgetop_core::file_cache::read_cached_u64(&disksize_path),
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
}

pub fn get_cpu_stats() -> CpuStats {
    edgetop_core::file_cache::read_cached_bytes_with("/proc/stat", |bytes| {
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
                    }
                    break;
                }
            }
        }
        stats
    })
    .unwrap_or_default()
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

/// Read thread-level placement and affinity for a specific PID.
/// `is_big_core` is a predicate determining if core index belongs to the big cluster.
/// Returns `(threads, distribution, little_count, big_count, little_ticks, big_ticks)`.
pub fn get_process_threads_placement_with_predicate<F>(
    pid: u32,
    is_big_core: F,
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
    get_process_threads_placement_with_predicate_opts(pid, is_big_core, true)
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

/// Fields that `--proc` tracking reads (name, exe, argv, CPU, RSS).
fn tracked_refresh_kind() -> sysinfo::ProcessRefreshKind {
    // Threads are read from /proc/<pid>/task by get_process_threads_placement_with_predicate.
    sysinfo::ProcessRefreshKind::nothing()
        .without_tasks()
        .with_cpu()
        .with_memory()
        .with_exe(sysinfo::UpdateKind::OnlyIfNotSet)
        .with_cmd(sysinfo::UpdateKind::OnlyIfNotSet)
}

/// Name pre-filter result for one pid of the `--proc` scan.
struct KnownPid {
    may_match: bool,
    checked: Instant,
    /// `/proc/<pid>/comm` at the last check, lowercase. An `exec` changes it, so a re-check
    /// reads only this file and runs the full check only when it differs.
    comm: String,
}

struct TrackScan {
    known: HashMap<u32, KnownPid>,
    prev_matched: Vec<sysinfo::Pid>,
}

static TRACK_SCAN: Mutex<Option<TrackScan>> = Mutex::new(None);

/// A pid is name-checked again after this long, so that an `exec` into a tracked binary is seen.
const TRACK_RECHECK: Duration = Duration::from_secs(5);

/// Cheap superset of [`process_matches_patterns`]: comm, exe basename or argv[0] basename
/// contains a pattern. `patterns_lower` are lowercase.
#[cfg(unix)]
fn read_comm_lower_at_buf<'a>(
    proc_dir_fd: i32,
    pid_bytes: &[u8],
    buf: &'a mut [u8; 64],
) -> std::borrow::Cow<'a, str> {
    let mut rel = [0u8; 32];
    if pid_bytes.len() + 5 >= rel.len() {
        return std::borrow::Cow::Borrowed("");
    }
    rel[..pid_bytes.len()].copy_from_slice(pid_bytes);
    rel[pid_bytes.len()..pid_bytes.len() + 5].copy_from_slice(b"/comm");
    let Some(bytes) =
        crate::proc_scan::read_file_at_stack(proc_dir_fd, &rel[..pid_bytes.len() + 5], buf)
    else {
        return std::borrow::Cow::Borrowed("");
    };
    let n = bytes.len();
    if buf[..n].is_ascii() {
        let mut end = n;
        while end > 0 && buf[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        let mut start = 0usize;
        while start < end && buf[start].is_ascii_whitespace() {
            start += 1;
        }
        buf[start..end].make_ascii_lowercase();
        std::borrow::Cow::Borrowed(std::str::from_utf8(&buf[start..end]).unwrap_or(""))
    } else {
        std::borrow::Cow::Owned(String::from_utf8_lossy(&buf[..n]).trim().to_lowercase())
    }
}

#[cfg(not(unix))]
fn read_comm_lower(pid: u32) -> String {
    fs::read_to_string(format!("/proc/{}/comm", pid))
        .map(|c| c.trim().to_lowercase())
        .unwrap_or_default()
}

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
/// once (and again after [`TRACK_RECHECK`]), and only the candidates (plus last tick's, so that
/// exits are seen) are refreshed. [`process_matches_patterns`] still makes the final decision.
pub fn refresh_tracked_processes(sys: &mut System, patterns: &[String]) {
    if !crate::file_cache::is_default_sysfs_root() || patterns.is_empty() {
        sys.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::All,
            true,
            tracked_refresh_kind(),
        );
        return;
    }
    let prefilter_section = edgetop_core::prof::section("proc.prefilter");
    let patterns_lower: Vec<String> = patterns.iter().map(|p| p.to_lowercase()).collect();
    let me = std::process::id();
    let now = Instant::now();
    let mut guard = TRACK_SCAN.lock().unwrap_or_else(|e| e.into_inner());
    let scan = guard.get_or_insert_with(|| TrackScan {
        known: HashMap::new(),
        prev_matched: Vec::new(),
    });

    let mut present = std::collections::HashSet::with_capacity(scan.known.len().max(256));
    let mut matched = Vec::new();
    #[cfg(unix)]
    let proc_dir_file = fs::File::open("/proc").ok();
    #[cfg(unix)]
    let mut comm_buf = [0u8; 64];

    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(pid_str) = fname.to_str() else {
                continue;
            };
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            present.insert(pid);
            let may_match = match scan.known.get_mut(&pid) {
                Some(k) if now.duration_since(k.checked) < TRACK_RECHECK => k.may_match,
                Some(k) => {
                    #[cfg(unix)]
                    let comm = match proc_dir_file {
                        Some(ref df) => {
                            use std::os::unix::io::AsRawFd;
                            read_comm_lower_at_buf(
                                df.as_raw_fd(),
                                pid_str.as_bytes(),
                                &mut comm_buf,
                            )
                        }
                        None => std::borrow::Cow::Borrowed(""),
                    };
                    #[cfg(not(unix))]
                    let comm = std::borrow::Cow::Owned(read_comm_lower(pid));

                    if comm.as_ref() != k.comm {
                        k.may_match =
                            pid != me && pid_may_match(pid, comm.as_ref(), &patterns_lower);
                        k.comm.clear();
                        k.comm.push_str(comm.as_ref());
                    }
                    k.checked = now;
                    k.may_match
                }
                None => {
                    #[cfg(unix)]
                    let comm = match proc_dir_file {
                        Some(ref df) => {
                            use std::os::unix::io::AsRawFd;
                            read_comm_lower_at_buf(
                                df.as_raw_fd(),
                                pid_str.as_bytes(),
                                &mut comm_buf,
                            )
                        }
                        None => std::borrow::Cow::Borrowed(""),
                    };
                    #[cfg(not(unix))]
                    let comm = std::borrow::Cow::Owned(read_comm_lower(pid));

                    let may_match = pid != me && pid_may_match(pid, comm.as_ref(), &patterns_lower);
                    scan.known.insert(
                        pid,
                        KnownPid {
                            may_match,
                            checked: now,
                            comm: comm.into_owned(),
                        },
                    );
                    may_match
                }
            };
            if may_match {
                matched.push(sysinfo::Pid::from_u32(pid));
            }
        }
    }
    scan.known.retain(|pid, _| present.contains(pid));

    let mut to_update = matched.clone();
    for pid in &scan.prev_matched {
        if !to_update.contains(pid) {
            to_update.push(*pid);
        }
    }
    scan.prev_matched = matched;
    drop(guard);
    drop(prefilter_section);

    let _s = edgetop_core::prof::section("proc.sysinfo");
    sys.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::Some(&to_update),
        true,
        tracked_refresh_kind(),
    );
}

pub fn process_matches_patterns(process: &Process, patterns: &[String], current_pid: u32) -> bool {
    let pid_u32 = process.pid().as_u32();

    if pid_u32 == current_pid {
        return false;
    }

    let name = process.name().to_string_lossy();
    let name_lower = name.to_lowercase();

    if name_lower == "sudo"
        || name_lower == "timeout"
        || name_lower == "ventop-ai"
        || name_lower == "grep"
    {
        return false;
    }

    let exe_name = process
        .exe()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let exe_lower = exe_name.to_lowercase();

    // Extract basename of first cmdline token (argv[0])
    let first_cmd = process
        .cmd()
        .first()
        .map(|arg| {
            let s = arg.to_string_lossy();
            std::path::Path::new(s.as_ref())
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_else(|| s.to_string())
        })
        .unwrap_or_default()
        .to_lowercase();

    // Check if this process is an interactive or script shell (bash, sh, zsh, etc.)
    let is_shell = name_lower == "bash"
        || name_lower == "sh"
        || name_lower == "dash"
        || name_lower == "zsh"
        || exe_lower == "bash";

    let matched = patterns.iter().any(|pat| {
        let pat_lower = pat.to_lowercase();

        // Unless the user explicitly asked to track "bash" or "sh", do not match shells
        if is_shell && pat_lower != "bash" && pat_lower != "sh" && pat_lower != "zsh" {
            return false;
        }

        name_lower.contains(&pat_lower)
            || exe_lower.contains(&pat_lower)
            || first_cmd.contains(&pat_lower)
    });

    // Reading /proc/<pid>/status is the expensive check: do it only for name matches.
    matched && !is_secondary_thread(pid_u32)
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

pub fn get_tracked_processes_with_predicate_opts<F>(
    sys: &System,
    patterns: &[String],
    is_big_core: F,
    include_threads: bool,
) -> Vec<ProcessAffinityProfile>
where
    F: Fn(u32) -> bool + Copy,
{
    if patterns.is_empty() {
        return Vec::new();
    }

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
            let (
                threads,
                core_distribution,
                little_cores_count,
                big_cores_count,
                little_ticks,
                big_ticks,
            ) = edgetop_core::prof::time("proc.threads", || {
                get_process_threads_placement_with_predicate_opts(
                    pid_u32,
                    is_big_core,
                    include_threads,
                )
            });
            let total_threads = little_cores_count + big_cores_count;
            let thread_count = if total_threads > 0 { total_threads } else { 1 };
            let rss_bytes = process.memory();
            let rss_mb = rss_bytes / (1024 * 1024);

            let total_cpu = process.cpu_usage();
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

            profiles.push(ProcessAffinityProfile {
                pid: pid_u32,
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
            });
        }
    }

    profiles.sort_by(busiest_first);
    profiles
}

#[cfg(test)]
mod tests {
    use super::*;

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
