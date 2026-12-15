// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

//! Low-level `/proc` inspection helpers and unified `/proc` sweep.
//!
//! Uses stack-allocated buffers and `openat`/`readlinkat` on Unix to avoid per-FD `PathBuf`
//! and `String` heap allocations when scanning `/proc/<pid>/fd` and `/proc/<pid>/fdinfo`.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Read a procfs/sysfs file relative to an open directory descriptor into a stack buffer,
/// looping to EOF (retrying `EINTR`). Returns `None` if unreadable or if the file exceeds `buf.len()`.
#[cfg(unix)]
pub fn read_file_at_stack<'a>(
    dir_fd: i32,
    name_bytes: &[u8],
    buf: &'a mut [u8],
) -> Option<&'a [u8]> {
    use std::ffi::CStr;
    if name_bytes.is_empty() || name_bytes.len() >= 128 || name_bytes.contains(&0) {
        return None;
    }
    let mut name_buf = [0u8; 128];
    name_buf[..name_bytes.len()].copy_from_slice(name_bytes);
    let c_name = CStr::from_bytes_with_nul(&name_buf[..=name_bytes.len()]).ok()?;

    // SAFETY: `dir_fd` is an open directory fd and `c_name` is a NUL-terminated relative path.
    let fd = unsafe { libc::openat(dir_fd, c_name.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let mut total = 0usize;
    let res = loop {
        if total == buf.len() {
            break None;
        }
        // SAFETY: `fd` is a valid opened descriptor and `buf[total..]` is valid writable memory.
        let r = unsafe {
            libc::read(
                fd,
                buf[total..].as_mut_ptr() as *mut libc::c_void,
                buf.len() - total,
            )
        };
        if r > 0 {
            total += r as usize;
        } else if r == 0 {
            break Some(&buf[..total]);
        } else {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break None;
        }
    };
    // SAFETY: `fd` was returned by `openat` above and is closed exactly once.
    unsafe {
        libc::close(fd);
    }
    res
}

/// Read symlink target relative to an open `/proc/<pid>/fd` directory descriptor into a stack buffer.
#[cfg(unix)]
pub fn readlink_at_stack<'a>(
    dir_fd: i32,
    name_bytes: &[u8],
    buf: &'a mut [u8; 128],
) -> Option<&'a [u8]> {
    use std::ffi::CStr;
    if name_bytes.is_empty() || name_bytes.len() >= 64 || name_bytes.contains(&0) {
        return None;
    }
    let mut name_buf = [0u8; 64];
    name_buf[..name_bytes.len()].copy_from_slice(name_bytes);
    let c_name = CStr::from_bytes_with_nul(&name_buf[..=name_bytes.len()]).ok()?;

    // SAFETY: `dir_fd` is an open directory fd and `c_name` is a NUL-terminated entry name.
    let n = unsafe {
        libc::readlinkat(
            dir_fd,
            c_name.as_ptr(),
            buf.as_mut_ptr() as *mut libc::c_char,
            buf.len(),
        )
    };
    if n <= 0 {
        return None;
    }
    Some(&buf[..(n as usize).min(buf.len())])
}

/// Read a small file into a caller-supplied stack buffer without `statx` or heap allocation,
/// retrying `EINTR` and reading to EOF if it fits within `buf`.
pub fn read_small_file_stack<'a>(path: &Path, buf: &'a mut [u8]) -> Option<&'a [u8]> {
    use std::io::Read;
    let mut file = File::open(path).ok()?;
    let mut total = 0usize;
    loop {
        if total == buf.len() {
            return Some(&buf[..total]);
        }
        match file.read(&mut buf[total..]) {
            Ok(0) => return Some(&buf[..total]),
            Ok(n) => total += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
}

/// Read `/proc/<pid>/cmdline` bytes using a 4 KB stack buffer, falling back to `fs::read` if full.
fn read_cmdline_bytes(path: &Path, stack_buf: &mut [u8; 4096]) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut file = File::open(path).ok()?;
    let mut total = 0usize;
    loop {
        if total == stack_buf.len() {
            let mut full = Vec::with_capacity(8192);
            full.extend_from_slice(&stack_buf[..total]);
            let _ = file.read_to_end(&mut full);
            return Some(full);
        }
        match file.read(&mut stack_buf[total..]) {
            Ok(0) => return Some(stack_buf[..total].to_vec()),
            Ok(n) => total += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
}

/// Check if a `/proc/<pid>/cmdline` file is empty (kernel thread) using a 1-byte stack read.
pub fn is_empty_cmdline(cmdline_path: &Path) -> bool {
    use std::io::Read;
    let mut buf = [0u8; 1];
    let Ok(mut file) = File::open(cmdline_path) else {
        return true;
    };
    loop {
        match file.read(&mut buf) {
            Ok(0) => return true,
            Ok(_) => return false,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return true,
        }
    }
}

/// Parse the last allocated pid (field 5) from `/proc/loadavg` content.
fn parse_loadavg_last_pid(content: &[u8]) -> Option<u32> {
    std::str::from_utf8(content)
        .ok()?
        .split_ascii_whitespace()
        .nth(4)?
        .parse()
        .ok()
}

/// Read the most recently allocated pid (`/proc/loadavg` field 5).
///
/// The value is for the pid namespace of the reader. Every fork and thread creation in that
/// namespace changes it, so an unchanged value means that no process appeared since the previous
/// read. If `/proc` belongs to another pid namespace, a new process there does not change the
/// value and is found by the 15 s unified sweep. Returns `None` if the file cannot be read or
/// parsed.
pub fn read_last_pid() -> Option<u32> {
    let mut buf = [0u8; 128];
    parse_loadavg_last_pid(read_small_file_stack(Path::new("/proc/loadavg"), &mut buf)?)
}

/// Whether a `/proc` walk for new pids is needed: `last_pid_now` is the value read just before
/// the walk, `last_pid_at_prev_walk` the value read before the previous walk. An unknown value on
/// either side always walks.
pub fn new_pid_walk_needed(last_pid_now: Option<u32>, last_pid_at_prev_walk: Option<u32>) -> bool {
    match (last_pid_now, last_pid_at_prev_walk) {
        (Some(now), Some(prev)) => now != prev,
        _ => true,
    }
}

/// How long a newly seen pid that is not a client yet stays pending before it is parked.
///
/// A new process can be seen between fork and exec (with the comm and cmdline of its parent),
/// as a shell that execs the client later, or after exec but before it opens its device. Exec and
/// open allocate no pid, so the last-pid gate of the new-pid walk does not see them; pending pids
/// are re-inspected on every rescan instead, until this window ends.
pub const PENDING_PID_WINDOW: Duration = Duration::from_secs(3);

/// Upper bound of a pending map. When it is full, a new non-client pid is parked at once (until
/// the next 15 s sweep), as before the pending map.
pub const PENDING_PID_MAX: usize = 256;

/// Result of re-inspecting a pending pid.
pub enum PendingCheck<T> {
    /// The pid is a client now.
    Client(T),
    /// The pid is still not a client.
    NotYet,
    /// The process has exited.
    Gone,
}

/// Newly seen pids that are not clients yet (pid -> first seen). They are re-inspected on every
/// rescan for `PENDING_PID_WINDOW`, then parked as non-clients.
#[derive(Default)]
pub struct PendingPids {
    first_seen: HashMap<u32, Instant>,
}

impl PendingPids {
    pub fn is_empty(&self) -> bool {
        self.first_seen.is_empty()
    }

    pub fn contains(&self, pid: u32) -> bool {
        self.first_seen.contains_key(&pid)
    }

    /// Keep a newly seen pid that is not a client pending. Returns `true` when the map is full:
    /// then the caller parks the pid at once.
    pub fn defer(&mut self, pid: u32, now: Instant) -> bool {
        if self.first_seen.contains_key(&pid) {
            return false;
        }
        if self.first_seen.len() >= PENDING_PID_MAX {
            return true;
        }
        self.first_seen.insert(pid, now);
        false
    }

    /// Re-inspect every pending pid. A pid that is a client now is removed and returned; an
    /// exited pid is removed; a pid that is still not a client after `PENDING_PID_WINDOW` is
    /// removed and given to `park`.
    pub fn recheck<T>(
        &mut self,
        now: Instant,
        mut inspect: impl FnMut(u32) -> PendingCheck<T>,
        mut park: impl FnMut(u32),
    ) -> Vec<(u32, T)> {
        let mut clients = Vec::new();
        self.first_seen.retain(|&pid, first| match inspect(pid) {
            PendingCheck::Client(t) => {
                clients.push((pid, t));
                false
            }
            PendingCheck::Gone => false,
            PendingCheck::NotYet => {
                if now.saturating_duration_since(*first) >= PENDING_PID_WINDOW {
                    park(pid);
                    false
                } else {
                    true
                }
            }
        });
        clients
    }

    /// Update after a full sweep that found `non_clients`. A pid that is pending stays pending
    /// with its first-seen time; a pid that `seen_before` does not know (new since the previous
    /// cache) goes pending, first seen `now`. Both are removed from `non_clients`. Pending pids
    /// that the sweep found as clients, or did not see (exited), are dropped.
    pub fn after_sweep(
        &mut self,
        non_clients: &mut HashSet<u32>,
        seen_before: impl Fn(u32) -> bool,
        now: Instant,
    ) {
        let old = std::mem::take(&mut self.first_seen);
        non_clients.retain(|&pid| {
            let first = match old.get(&pid) {
                Some(&first) => first,
                None if !seen_before(pid) => now,
                None => return true,
            };
            if self.first_seen.len() >= PENDING_PID_MAX {
                return true;
            }
            self.first_seen.insert(pid, first);
            false
        });
    }
}

/// Zero-allocation ASCII case-insensitive substring check.
pub fn contains_ascii_icase(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

#[derive(Clone)]
pub struct UnifiedFastRpcCandidate {
    pub pid: u32,
    pub name: String,
    pub cmdline: String,
    pub open_fastrpc_nodes: Vec<String>,
    pub fd_read_success: bool,
}

#[derive(Clone)]
pub struct UnifiedProcSweep {
    pub timestamp: Instant,
    pub drm_clients: Vec<(u32, Vec<String>)>,
    pub non_drm_pids: HashSet<u32>,
    pub fastrpc_candidates: Vec<UnifiedFastRpcCandidate>,
    pub non_fastrpc_pids: HashSet<u32>,
}

/// The shared sweep and the last pid read just before its walk (the X06 gate value).
static UNIFIED_SWEEP: Mutex<Option<(UnifiedProcSweep, Option<u32>)>> = Mutex::new(None);

const UNIFIED_SWEEP_COALESCE_TTL: Duration = Duration::from_millis(1500);

/// A consumer adopts a shared sweep that is newer than its own and at most this old, so the gpu
/// and fastrpc 15 s sweeps stay in phase. Both consumers are called on every 1 s tick, so the
/// adoption lag is 0 or 1 tick; the bound leaves room for one late tick.
const UNIFIED_SWEEP_ADOPT_MAX_AGE: Duration = Duration::from_millis(2500);

/// Reset the shared `/proc` sweep cache (used in tests and tracker resets).
pub fn reset_unified_proc_sweep() {
    if let Ok(mut guard) = UNIFIED_SWEEP.lock() {
        *guard = None;
    }
}

/// Scan `/proc` once and extract both DRM GPU clients and FastRPC NPU clients.
///
/// Within `UNIFIED_SWEEP_COALESCE_TTL`, concurrent/same-tick callers (`gpu` and `hexagon::fastrpc`)
/// reuse the same sweep without walking `/proc` twice. Also returns the last pid read just before
/// the walk, for the new-pid walk gate of the caller; it is `None` when the walk did not complete
/// (`read_dir` of `/proc` failed or an entry could not be read), so the caller walks again.
pub fn get_or_run_unified_sweep<F>(
    force_refresh: bool,
    parse_drm_fdinfo: F,
) -> (UnifiedProcSweep, Option<u32>)
where
    F: Fn(&str) -> Option<(Option<u64>, u64, u64)>,
{
    if !force_refresh {
        if let Ok(guard) = UNIFIED_SWEEP.lock() {
            if let Some((ref cached, last_pid)) = *guard {
                if cached.timestamp.elapsed() < UNIFIED_SWEEP_COALESCE_TTL {
                    return (cached.clone(), last_pid);
                }
            }
        }
    }

    let (fresh, last_pid) = edgetop_core::prof::time("proc_sweep", || {
        let last_pid = read_last_pid();
        let (sweep, complete) = run_unified_sweep(Path::new("/proc"), &parse_drm_fdinfo);
        // An incomplete walk must not gate the next new-pid walk.
        (sweep, last_pid.filter(|_| complete))
    });
    if let Ok(mut guard) = UNIFIED_SWEEP.lock() {
        *guard = Some((fresh.clone(), last_pid));
    }
    (fresh, last_pid)
}

/// Whether a consumer whose own last full sweep is `own_full_sweep` adopts a shared sweep taken
/// at `shared`: the shared one is newer and at most `UNIFIED_SWEEP_ADOPT_MAX_AGE` old at `now`.
fn unified_sweep_adoptable(shared: Instant, own_full_sweep: Instant, now: Instant) -> bool {
    shared > own_full_sweep && now.saturating_duration_since(shared) <= UNIFIED_SWEEP_ADOPT_MAX_AGE
}

/// The shared sweep (with its pre-walk last pid) if it is newer than `own_full_sweep` and at most
/// `UNIFIED_SWEEP_ADOPT_MAX_AGE` old. A consumer calls this on every call, before its own TTL
/// tests, and adopts the result in place of its own next full sweep.
pub fn newer_unified_sweep(own_full_sweep: Instant) -> Option<(UnifiedProcSweep, Option<u32>)> {
    let guard = UNIFIED_SWEEP.lock().ok()?;
    let (cached, last_pid) = guard.as_ref()?;
    unified_sweep_adoptable(cached.timestamp, own_full_sweep, Instant::now())
        .then(|| (cached.clone(), *last_pid))
}

fn is_shell_name(name_lower: &str) -> bool {
    matches!(name_lower, "bash" | "sh" | "dash" | "zsh")
        || name_lower.ends_with(".sh")
        || name_lower.ends_with(".s")
}

fn is_fastrpc_daemon(name: &str, cmdline: &str) -> bool {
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

    DAEMON_BLACKLIST.iter().any(|d| {
        contains_ascii_icase(name_bytes, d)
            || contains_ascii_icase(first_cmd_word, d)
            || cmd_bytes
                .windows(d.len() + 1)
                .any(|w| w[0] == b'/' && w[1..].eq_ignore_ascii_case(d))
    })
}

fn is_npu_cmdline_candidate(name: &str, cmdline: &str) -> bool {
    let nb = name.as_bytes();
    let is_npu_binary = contains_ascii_icase(nb, b"llama")
        || contains_ascii_icase(nb, b"qnn")
        || contains_ascii_icase(nb, b"snpe");
    if !is_npu_binary {
        return false;
    }

    let has_explicit_htp = cmdline.contains("-dev HTP")
        || cmdline.contains("--device HTP")
        || cmdline.contains("HTP0")
        || cmdline.contains("libggml-hexagon")
        || contains_ascii_icase(nb, b"qnn")
        || contains_ascii_icase(nb, b"snpe");
    let is_cpu_only_flags = cmdline.contains("--embedding")
        || cmdline.contains("-ngl 0")
        || cmdline.contains("--n-gpu-layers 0");

    has_explicit_htp
        || (!is_cpu_only_flags && (cmdline.contains("-m") || cmdline.contains("--model")))
}

/// Inspect `/proc/<pid>/fd` once for both DRM nodes and CDSP FastRPC nodes.
///
/// For DRM nodes, verifies `fdinfo/<fd>` exposes DRM driver/engine metrics and deduplicates
/// within the same `(dri_device_target, drm-client-id)` pair so unrelated devices never collide.
pub fn inspect_pid_fds_for_drm_and_cdsp<F>(
    pid_dir: &Path,
    parse_drm_fdinfo: &F,
) -> (Vec<String>, Vec<String>, bool)
where
    F: Fn(&str) -> Option<(Option<u64>, u64, u64)>,
{
    let fd_dir = pid_dir.join("fd");
    let mut drm_raw_fds: Vec<(String, String)> = Vec::new();
    let mut cdsp_nodes: Vec<String> = Vec::new();
    let mut fd_read_success = false;

    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::io::AsRawFd;

        if let Ok(fd_dir_file) = File::open(&fd_dir) {
            if let Ok(entries) = fs::read_dir(&fd_dir) {
                fd_read_success = true;
                let dir_fd = fd_dir_file.as_raw_fd();
                let mut link_buf = [0u8; 128];

                for entry in entries.flatten() {
                    let fname = entry.file_name();
                    let fname_bytes = fname.as_bytes();
                    if let Some(target_bytes) =
                        readlink_at_stack(dir_fd, fname_bytes, &mut link_buf)
                    {
                        if target_bytes.starts_with(b"/dev/dri/card")
                            || target_bytes.starts_with(b"/dev/dri/renderD")
                        {
                            if let (Ok(fd_str), Ok(tgt_str)) = (
                                std::str::from_utf8(fname_bytes),
                                std::str::from_utf8(target_bytes),
                            ) {
                                drm_raw_fds.push((fd_str.to_string(), tgt_str.to_string()));
                            }
                        } else if target_bytes == b"/dev/fastrpc-cdsp"
                            || target_bytes == b"/dev/fastrpc-cdsp-secure"
                            || target_bytes.ends_with(b"/fastrpc-cdsp")
                            || target_bytes.ends_with(b"/fastrpc-cdsp-secure")
                        {
                            let node = String::from_utf8_lossy(target_bytes).into_owned();
                            if !cdsp_nodes.contains(&node) {
                                cdsp_nodes.push(node);
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(not(unix))]
    {
        if let Ok(entries) = fs::read_dir(&fd_dir) {
            fd_read_success = true;
            for entry in entries.flatten() {
                if let Ok(target) = fs::read_link(entry.path()) {
                    let t_str = target.to_string_lossy();
                    if t_str.starts_with("/dev/dri/card") || t_str.starts_with("/dev/dri/renderD") {
                        drm_raw_fds.push((
                            entry.file_name().to_string_lossy().into_owned(),
                            t_str.to_string(),
                        ));
                    } else if t_str == "/dev/fastrpc-cdsp"
                        || t_str == "/dev/fastrpc-cdsp-secure"
                        || t_str.ends_with("/fastrpc-cdsp")
                        || t_str.ends_with("/fastrpc-cdsp-secure")
                    {
                        let node = t_str.to_string();
                        if !cdsp_nodes.contains(&node) {
                            cdsp_nodes.push(node);
                        }
                    }
                }
            }
        }
    }

    if drm_raw_fds.is_empty() {
        return (Vec::new(), cdsp_nodes, fd_read_success);
    }

    let fdinfo_dir = pid_dir.join("fdinfo");
    if !fdinfo_dir.exists() {
        let raw_only = drm_raw_fds.into_iter().map(|(fd, _)| fd).collect();
        return (raw_only, cdsp_nodes, fd_read_success);
    }

    let drm_fds = filter_and_dedup_drm_fds(&fdinfo_dir, drm_raw_fds, parse_drm_fdinfo);

    (drm_fds, cdsp_nodes, fd_read_success)
}

/// Filter DRM fds to those exposing DRM fdinfo metrics and deduplicate by `(device_target, drm-client-id)`.
pub fn filter_and_dedup_drm_fds<F>(
    fdinfo_dir: &Path,
    raw_fds: Vec<(String, String)>,
    parse_drm_fdinfo: &F,
) -> Vec<String>
where
    F: Fn(&str) -> Option<(Option<u64>, u64, u64)>,
{
    if !fdinfo_dir.exists() {
        return raw_fds.into_iter().map(|(fd, _)| fd).collect();
    }

    let mut kept = Vec::with_capacity(raw_fds.len());
    let mut seen_clients: Vec<(String, u64)> = Vec::new();
    let mut buf = [0u8; 2048];

    #[cfg(unix)]
    let dir_file = File::open(fdinfo_dir).ok();

    for (fd_str, target) in raw_fds {
        let fallback_string;
        #[cfg(unix)]
        let content_bytes = if let Some(ref df) = dir_file {
            use std::os::unix::io::AsRawFd;
            match read_file_at_stack(df.as_raw_fd(), fd_str.as_bytes(), &mut buf) {
                Some(b) => Some(b),
                None => {
                    fallback_string = fs::read(fdinfo_dir.join(&fd_str)).ok();
                    fallback_string.as_deref()
                }
            }
        } else {
            None
        };
        #[cfg(not(unix))]
        let content_bytes = match read_small_file_stack(&fdinfo_dir.join(&fd_str), &mut buf) {
            Some(b) if b.len() < buf.len() => Some(b),
            _ => {
                fallback_string = fs::read(fdinfo_dir.join(&fd_str)).ok();
                fallback_string.as_deref()
            }
        };

        if let Some(bytes) = content_bytes {
            if let Ok(content) = std::str::from_utf8(bytes) {
                if let Some((client_id, _, _)) = parse_drm_fdinfo(content) {
                    if let Some(cid) = client_id {
                        if seen_clients.iter().any(|(t, c)| *c == cid && t == &target) {
                            continue;
                        }
                        seen_clients.push((target, cid));
                    }
                    kept.push(fd_str);
                }
            }
        }
    }

    kept
}

/// Walk `proc_dir` once. The flag is `false` when the walk did not complete: `read_dir` failed
/// or an entry could not be read.
fn run_unified_sweep<F>(proc_dir: &Path, parse_drm_fdinfo: &F) -> (UnifiedProcSweep, bool)
where
    F: Fn(&str) -> Option<(Option<u64>, u64, u64)>,
{
    let now = Instant::now();
    let current_pid = std::process::id();
    let mut drm_clients = Vec::new();
    let mut non_drm_pids = HashSet::new();
    let mut fastrpc_candidates = Vec::new();
    let mut non_fastrpc_pids = HashSet::new();

    let entries = match fs::read_dir(proc_dir) {
        Ok(e) => e,
        Err(_) => {
            let sweep = UnifiedProcSweep {
                timestamp: now,
                drm_clients,
                non_drm_pids,
                fastrpc_candidates,
                non_fastrpc_pids,
            };
            return (sweep, false);
        }
    };
    let mut complete = true;

    let mut cmd_buf = [0u8; 4096];
    let mut comm_buf = [0u8; 64];

    for entry in entries {
        let Ok(entry) = entry else {
            complete = false;
            continue;
        };
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid == current_pid {
            continue;
        }

        let pid_path = entry.path();
        let Some(cmd_bytes) = read_cmdline_bytes(&pid_path.join("cmdline"), &mut cmd_buf) else {
            non_drm_pids.insert(pid);
            non_fastrpc_pids.insert(pid);
            continue;
        };
        if cmd_bytes.is_empty() {
            non_drm_pids.insert(pid);
            non_fastrpc_pids.insert(pid);
            continue;
        }

        let (drm_fds, open_fastrpc_nodes, fd_read_success) =
            inspect_pid_fds_for_drm_and_cdsp(&pid_path, parse_drm_fdinfo);

        if !drm_fds.is_empty() {
            drm_clients.push((pid, drm_fds));
        } else {
            non_drm_pids.insert(pid);
        }

        let name = read_small_file_stack(&pid_path.join("comm"), &mut comm_buf)
            .map(|b| String::from_utf8_lossy(b).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".to_string());
        let name_lower = name.to_lowercase();

        if is_shell_name(&name_lower) {
            non_fastrpc_pids.insert(pid);
            continue;
        }

        let cmdline = cmd_bytes
            .split(|&b| b == 0)
            .map(|s| String::from_utf8_lossy(s))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");

        if is_fastrpc_daemon(&name, &cmdline) {
            non_fastrpc_pids.insert(pid);
            continue;
        }

        let is_qualified = if fd_read_success {
            !open_fastrpc_nodes.is_empty()
        } else {
            is_npu_cmdline_candidate(&name, &cmdline)
        };

        if is_qualified {
            fastrpc_candidates.push(UnifiedFastRpcCandidate {
                pid,
                name,
                cmdline,
                open_fastrpc_nodes,
                fd_read_success,
            });
        } else {
            non_fastrpc_pids.insert(pid);
        }
    }

    let sweep = UnifiedProcSweep {
        timestamp: now,
        drm_clients,
        non_drm_pids,
        fastrpc_candidates,
        non_fastrpc_pids,
    };
    (sweep, complete)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::gpu::parse_drm_fdinfo_with_client;

    #[test]
    fn test_parse_loadavg_last_pid() {
        assert_eq!(
            parse_loadavg_last_pid(b"0.08 0.04 0.04 1/853 58856\n"),
            Some(58856)
        );
        assert_eq!(parse_loadavg_last_pid(b"0.08 0.04 0.04 1/853"), None);
        assert_eq!(parse_loadavg_last_pid(b"0.08 0.04 0.04 1/853 x"), None);
        assert_eq!(parse_loadavg_last_pid(b""), None);
    }

    #[test]
    fn test_new_pid_walk_needed() {
        assert!(!new_pid_walk_needed(Some(100), Some(100)));
        assert!(new_pid_walk_needed(Some(101), Some(100)));
        assert!(new_pid_walk_needed(None, Some(100)));
        assert!(new_pid_walk_needed(Some(100), None));
        assert!(new_pid_walk_needed(None, None));
    }

    #[test]
    fn test_unified_sweep_adoptable() {
        let own = Instant::now();
        let shared = own + Duration::from_millis(2000);
        // Newer and fresh: adopt.
        assert!(unified_sweep_adoptable(shared, own, shared));
        assert!(unified_sweep_adoptable(
            shared,
            own,
            shared + UNIFIED_SWEEP_ADOPT_MAX_AGE
        ));
        // Too old.
        assert!(!unified_sweep_adoptable(
            shared,
            own,
            shared + UNIFIED_SWEEP_ADOPT_MAX_AGE + Duration::from_millis(1)
        ));
        // The consumer's own sweep (same timestamp) or an older one: keep own.
        assert!(!unified_sweep_adoptable(own, own, own));
        assert!(!unified_sweep_adoptable(own, shared, shared));
    }

    #[test]
    fn test_filter_and_dedup_drm_fds_cross_device_collision_and_non_drm() {
        let tmp = tempfile::tempdir().unwrap();
        let fdinfo_dir = tmp.path().join("fdinfo");
        std::fs::create_dir_all(&fdinfo_dir).unwrap();

        // fd 12: evdi / card0 with no drm-engine-gpu and drm-client-id 1
        std::fs::write(fdinfo_dir.join("12"), "pos:\t0\nflags:\t02100002\n").unwrap();
        // fd 13: card0 with drm-driver: evdi and drm-client-id 3
        std::fs::write(
            fdinfo_dir.join("13"),
            "drm-driver:\tevdi\ndrm-client-id:\t3\n",
        )
        .unwrap();
        // fd 15 & 16: renderD128 with drm-driver: msm and same drm-client-id 3
        std::fs::write(
            fdinfo_dir.join("15"),
            "drm-driver:\tmsm\ndrm-client-id:\t3\ndrm-engine-gpu:\t100 ns\ndrm-total-memory:\t1024 KiB\n",
        )
        .unwrap();
        std::fs::write(
            fdinfo_dir.join("16"),
            "drm-driver:\tmsm\ndrm-client-id:\t3\ndrm-engine-gpu:\t100 ns\ndrm-total-memory:\t1024 KiB\n",
        )
        .unwrap();
        // fd 36: card4 with drm-driver: msm and same drm-client-id 3 (different DRM device!)
        std::fs::write(
            fdinfo_dir.join("36"),
            "drm-driver:\tmsm\ndrm-client-id:\t3\ndrm-engine-gpu:\t200 ns\ndrm-total-memory:\t2048 KiB\n",
        )
        .unwrap();

        let raw = vec![
            ("12".to_string(), "/dev/dri/card0".to_string()),
            ("13".to_string(), "/dev/dri/card0".to_string()),
            ("15".to_string(), "/dev/dri/renderD128".to_string()),
            ("16".to_string(), "/dev/dri/renderD128".to_string()),
            ("36".to_string(), "/dev/dri/card4".to_string()),
        ];

        let kept = filter_and_dedup_drm_fds(&fdinfo_dir, raw, &parse_drm_fdinfo_with_client);
        // fd 12 dropped (non-DRM); fd 13 kept (different device card0); fd 16 dropped (dup of 15 on renderD128); fd 36 kept (different device card4)
        assert_eq!(kept, vec!["13", "15", "36"]);
    }

    #[test]
    fn test_unified_sweep_synthetic_proc() {
        let tmp = tempfile::tempdir().unwrap();
        let proc_dir = tmp.path();

        // Kernel thread (empty cmdline)
        let p2 = proc_dir.join("2");
        std::fs::create_dir_all(&p2).unwrap();
        std::fs::write(p2.join("cmdline"), b"").unwrap();

        // Daemon cdsprpcd -> filtered out of FastRPC
        let p101 = proc_dir.join("101");
        std::fs::create_dir_all(p101.join("fd")).unwrap();
        std::fs::write(p101.join("comm"), "cdsprpcd\n").unwrap();
        std::fs::write(p101.join("cmdline"), b"/usr/sbin/cdsprpcd\0").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/dev/fastrpc-cdsp", p101.join("fd/0")).unwrap();

        // Real llama-server
        let p105 = proc_dir.join("105");
        std::fs::create_dir_all(p105.join("fd")).unwrap();
        std::fs::write(p105.join("comm"), "llama-server\n").unwrap();
        std::fs::write(
            p105.join("cmdline"),
            b"/opt/llama-server\0-m\0/models/m.gguf\0-dev\0HTP0\0",
        )
        .unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/dev/fastrpc-cdsp", p105.join("fd/0")).unwrap();

        let (sweep, complete) = run_unified_sweep(proc_dir, &parse_drm_fdinfo_with_client);
        assert!(complete);
        assert!(sweep.non_drm_pids.contains(&2));
        assert!(sweep.non_fastrpc_pids.contains(&2));
        assert!(sweep.non_fastrpc_pids.contains(&101));
        assert_eq!(sweep.fastrpc_candidates.len(), 1);
        assert_eq!(sweep.fastrpc_candidates[0].pid, 105);
    }

    #[test]
    fn test_pending_pids_recheck_window() {
        let t0 = Instant::now();
        let mut pending = PendingPids::default();
        assert!(!pending.defer(10, t0));
        assert!(!pending.defer(11, t0));
        assert!(!pending.defer(12, t0));
        assert!(
            !pending.defer(10, t0 + Duration::from_secs(1)),
            "already pending"
        );
        assert!(pending.contains(10) && !pending.is_empty());

        // Within the window: 10 becomes a client, 11 exits, 12 stays pending.
        let mut parked = Vec::new();
        let clients = pending.recheck(
            t0 + Duration::from_secs(1),
            |pid| match pid {
                10 => PendingCheck::Client("fd"),
                11 => PendingCheck::Gone,
                _ => PendingCheck::NotYet,
            },
            |pid| parked.push(pid),
        );
        assert_eq!(clients, vec![(10, "fd")]);
        assert!(parked.is_empty());
        assert!(!pending.contains(10) && !pending.contains(11) && pending.contains(12));

        // Before the window ends 12 stays; at the window end it is parked.
        let clients = pending.recheck(
            t0 + PENDING_PID_WINDOW - Duration::from_millis(1),
            |_| PendingCheck::<()>::NotYet,
            |pid| parked.push(pid),
        );
        assert!(clients.is_empty() && parked.is_empty() && pending.contains(12));
        pending.recheck(
            t0 + PENDING_PID_WINDOW,
            |_| PendingCheck::<()>::NotYet,
            |pid| parked.push(pid),
        );
        assert_eq!(parked, vec![12]);
        assert!(pending.is_empty());
    }

    #[test]
    fn test_pending_pids_bounded() {
        let now = Instant::now();
        let mut pending = PendingPids::default();
        for pid in 0..PENDING_PID_MAX as u32 {
            assert!(!pending.defer(pid, now));
        }
        assert!(pending.defer(100_000, now), "full map parks at once");
        assert!(!pending.contains(100_000));

        let mut non_clients: HashSet<u32> = (200_000..200_010).collect();
        pending.after_sweep(&mut non_clients, |_| false, now);
        // The sweep saw none of the old pending pids: they are dropped, the new ones go pending.
        assert!(non_clients.is_empty());
        assert!(pending.contains(200_000) && !pending.contains(0));
    }

    #[test]
    fn test_pending_pids_after_sweep() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(2);
        let mut pending = PendingPids::default();
        pending.defer(5, t0); // still a non-client in the sweep: stays, first seen t0
        pending.defer(6, t0); // a client in the sweep: dropped
        pending.defer(7, t0); // exited before the sweep: dropped

        // 1 is a parked pid of the previous cache, 2 a client, 5 pending, 8 new.
        let mut non_clients: HashSet<u32> = [1, 5, 8].into_iter().collect();
        let seen_before = |pid: u32| pid == 1 || pid == 2;
        pending.after_sweep(&mut non_clients, seen_before, t1);
        assert_eq!(non_clients, [1].into_iter().collect());
        assert!(pending.contains(5) && pending.contains(8));
        assert!(!pending.contains(6) && !pending.contains(7));

        // 5 keeps its first-seen time (parked at t0 + window), 8 counts from the sweep.
        let mut parked = Vec::new();
        pending.recheck(
            t0 + PENDING_PID_WINDOW,
            |_| PendingCheck::<()>::NotYet,
            |pid| parked.push(pid),
        );
        assert_eq!(parked, vec![5]);
        assert!(pending.contains(8));
    }

    #[test]
    fn test_unified_sweep_missing_proc_dir_is_incomplete() {
        let tmp = tempfile::tempdir().unwrap();
        let (sweep, complete) =
            run_unified_sweep(&tmp.path().join("absent"), &parse_drm_fdinfo_with_client);
        assert!(!complete);
        assert!(sweep.drm_clients.is_empty() && sweep.fastrpc_candidates.is_empty());
    }
}
