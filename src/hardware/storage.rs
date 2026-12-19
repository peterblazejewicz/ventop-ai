// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use crate::file_cache::{is_default_sysfs_root, read_cached_bytes_with, resolve_sysfs_path};
use crate::tick_cache;
use edgetop_core::prof;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

/// Telemetry for built-in eMMC (`mmcblk0`) or NVMe (`nvme0n1`) storage drive capacity and I/O
#[derive(Debug, Clone, Serialize, Default)]
pub struct StorageSnapshot {
    pub primary_device: String, // e.g. "mmcblk0"
    pub device_capacity_bytes: u64,
    pub root_total_bytes: u64,
    pub root_used_bytes: u64,
    pub root_available_bytes: u64,
    pub root_used_pct: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emmc_life_time: Option<String>, // e.g. "0x01 0x01"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emmc_pre_eol_info: Option<String>, // e.g. "0x01"
    pub reads_completed: u64,
    pub writes_completed: u64,
    pub read_bytes_total: u64,
    pub write_bytes_total: u64,
    pub io_in_flight: u64,
    pub io_ticks_ms: u64,
    pub read_bytes_per_sec: f64,
    pub write_bytes_per_sec: f64,
    pub read_iops: f64,
    pub write_iops: f64,
    pub util_pct: f32,
    /// Every built-in drive (eMMC, NVMe, SATA/USB disk), root drive first by name order.
    pub drives: Vec<DriveSnapshot>,
}

/// One mounted filesystem on a drive (from `/proc/mounts` and `statvfs`).
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct DriveMount {
    pub mount_point: String,
    pub partition: String, // e.g. "nvme0n1p1"
    pub fs_type: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub used_pct: f32,
}

/// One built-in block device with its mounted filesystems and I/O rates.
#[derive(Debug, Clone, Serialize, Default)]
pub struct DriveSnapshot {
    pub device: String, // e.g. "mmcblk0", "nvme0n1"
    pub kind: String,   // "emmc", "sd", "nvme", "disk", "virtio"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub capacity_bytes: u64,
    /// Mounted filesystems, largest first (the first one is the drive's main mount).
    pub mounts: Vec<DriveMount>,
    pub read_bytes_per_sec: f64,
    pub write_bytes_per_sec: f64,
    pub read_iops: f64,
    pub write_iops: f64,
    pub util_pct: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub firmware: Option<String>,
    /// NVMe Composite temperature (hwmon), refreshed every 10 s: each read is an admin command
    /// to the drive that takes about 8 ms on the Ventuno Q.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f32>,
    /// Drive's own warning limit for the Composite temperature (hwmon `temp1_max`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_max_c: Option<f32>,
    /// Drive's own critical limit for the Composite temperature (hwmon `temp1_crit`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_crit_c: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pcie_link: Option<PcieLink>,
}

/// PCIe link of an NVMe drive, current against the maximum both ends support.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct PcieLink {
    pub speed: String, // e.g. "16.0 GT/s"
    pub width: u8,
    pub max_speed: String,
    pub max_width: u8,
    /// True when the link trained below its maximum speed or width.
    pub degraded: bool,
}

#[derive(Clone, Copy)]
struct PrevBlockStat {
    reads_completed: u64,
    writes_completed: u64,
    read_bytes: u64,
    write_bytes: u64,
    io_ticks_ms: u64,
    timestamp: Instant,
}

static PREV_STORAGE_TRACKER: Mutex<Option<HashMap<String, PrevBlockStat>>> = Mutex::new(None);

/// Reset storage I/O delta tracker (useful for deterministic fixture tests)
pub fn reset_storage_tracker() {
    let mut guard = PREV_STORAGE_TRACKER
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *guard = None;
}

/// Parse `/sys/block/<dev>/stat` 11+ column kernel block I/O statistics line.
/// Columns (0-indexed):
/// 0: reads completed
/// 1: reads merged
/// 2: sectors read (512B each)
/// 3: time spent reading (ms)
/// 4: writes completed
/// 5: writes merged
/// 6: sectors written (512B each)
/// 7: time spent writing (ms)
/// 8: I/Os currently in progress
/// 9: time spent doing I/Os (io_ticks ms)
/// 10: weighted time spent doing I/Os (ms)
pub fn parse_block_stat_line(line: &str) -> Option<(u64, u64, u64, u64, u64, u64)> {
    let mut it = line.split_whitespace();
    let reads_completed = it.next()?.parse::<u64>().ok()?;
    let _reads_merged = it.next()?;
    let sectors_read = it.next()?.parse::<u64>().ok()?;
    let _time_reading = it.next()?;
    let writes_completed = it.next()?.parse::<u64>().ok()?;
    let _writes_merged = it.next()?;
    let sectors_written = it.next()?.parse::<u64>().ok()?;
    let _time_writing = it.next()?;
    let io_in_flight = it.next()?.parse::<u64>().ok()?;
    let io_ticks_ms = it.next()?.parse::<u64>().ok()?;

    Some((
        reads_completed,
        writes_completed,
        sectors_read.saturating_mul(512),
        sectors_written.saturating_mul(512),
        io_in_flight,
        io_ticks_ms,
    ))
}

fn parse_statvfs_triple<'a>(mut parts: impl Iterator<Item = &'a str>) -> Option<(u64, u64, u64)> {
    let tot = parts.next()?.parse::<u64>().ok()?;
    let used = parts.next()?.parse::<u64>().ok()?;
    let avail = parts.next()?.parse::<u64>().ok()?;
    Some((tot, used, avail))
}

/// `statvfs` of a mount point as `(total, used, available)` bytes.
///
/// Fixture overrides: `/sys/block/statvfs_mock` (lines `<mount> total used avail`) for any mount,
/// and `/sys/block/root_statvfs_mock` (`total used avail`) for `/`. Under a fixture root, mounts
/// other than `/` without a mock line return `None` so tests never read the host's filesystems.
fn query_statvfs(mount_point: &str) -> Option<(u64, u64, u64)> {
    let multi_mock = resolve_sysfs_path("/sys/block/statvfs_mock");
    if let Ok(content) = fs::read_to_string(&multi_mock) {
        for line in content.lines() {
            let mut parts = line.split_whitespace();
            if parts.next() == Some(mount_point) {
                if let Some(t) = parse_statvfs_triple(parts) {
                    return Some(t);
                }
            }
        }
    }
    if mount_point == "/" {
        // Allow mock fixture override via /sys/block/root_statvfs_mock (`total used avail`)
        let mock_path = resolve_sysfs_path("/sys/block/root_statvfs_mock");
        if let Ok(content) = fs::read_to_string(&mock_path) {
            if let Some(t) = parse_statvfs_triple(content.split_whitespace()) {
                return Some(t);
            }
        }
    } else if !is_default_sysfs_root() {
        return None;
    }

    #[cfg(unix)]
    {
        use std::ffi::CString;
        let root_c = CString::new(mount_point).ok()?;
        // SAFETY: `libc::statvfs` is a plain C struct; zero-initialization is valid before `statvfs` populates it.
        let mut vfs: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: Passing a valid NUL-terminated path "/" and pointer to stack-allocated `statvfs`.
        let rc = unsafe { libc::statvfs(root_c.as_ptr(), &mut vfs) };
        if rc == 0 {
            let frsize = if vfs.f_frsize > 0 {
                vfs.f_frsize as u64
            } else {
                vfs.f_bsize as u64
            };
            let total = (vfs.f_blocks as u64).saturating_mul(frsize);
            let free = (vfs.f_bfree as u64).saturating_mul(frsize);
            let avail = (vfs.f_bavail as u64).saturating_mul(frsize);
            let used = total.saturating_sub(free);
            return Some((total, used, avail));
        }
    }

    None
}

struct StaticStorageDeviceInfo {
    primary_device: String,
    stat_path: String,
    device_capacity_bytes: u64,
    emmc_life_time: Option<String>,
    emmc_pre_eol_info: Option<String>,
    drives: Vec<StaticDrive>,
}

/// Fixed facts of one built-in drive, read once at start.
struct StaticDrive {
    device: String,
    kind: &'static str,
    model: Option<String>,
    capacity_bytes: u64,
    stat_path: String,
    firmware: Option<String>,
    /// hwmon `temp1_input` (Composite) of an NVMe drive.
    temp_path: Option<String>,
    temp_max_c: Option<f32>,
    temp_crit_c: Option<f32>,
    /// PCI function directory of an NVMe controller (`current_link_speed` lives there).
    pci_dir: Option<String>,
}

/// True for whole-disk names of built-in drives: `mmcblkN` (not boot/rpmb areas), `nvmeXnY`
/// (not the hidden multipath `nvmeXcYnZ` paths), `sdX`, `vdX`.
fn is_drive_name(name: &str) -> bool {
    fn all_digits(s: &str) -> bool {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
    }
    fn all_letters(s: &str) -> bool {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase())
    }
    if let Some(rest) = name.strip_prefix("mmcblk") {
        return all_digits(rest);
    }
    if let Some(rest) = name.strip_prefix("nvme") {
        return match rest.split_once('n') {
            Some((ctrl, ns)) => all_digits(ctrl) && all_digits(ns),
            None => false,
        };
    }
    if let Some(rest) = name.strip_prefix("sd").or_else(|| name.strip_prefix("vd")) {
        return all_letters(rest);
    }
    false
}

/// True when `partition` (a `/dev/` basename) is `device` itself or one of its partitions:
/// `mmcblk0p71` and `nvme0n1p1` use a `p` separator, `sda1` and `vdb2` do not.
fn partition_of(partition: &str, device: &str) -> bool {
    match partition.strip_prefix(device) {
        Some("") => true,
        Some(rest) => {
            let digits = if device.ends_with(|c: char| c.is_ascii_digit()) {
                rest.strip_prefix('p').unwrap_or("")
            } else {
                rest
            };
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
        }
        None => false,
    }
}

fn read_trimmed(path: String) -> Option<String> {
    fs::read_to_string(resolve_sysfs_path(path))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// First `hwmonN` directory under a device directory (NVMe controllers register one).
fn find_hwmon_dir(device_dir: &str) -> Option<String> {
    let mut names: Vec<String> = fs::read_dir(resolve_sysfs_path(device_dir))
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| {
            n.strip_prefix("hwmon")
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    names.sort();
    names
        .into_iter()
        .next()
        .map(|n| format!("{}/{}", device_dir, n))
}

/// Leading number of a PCIe speed string such as "16.0 GT/s PCIe".
fn link_speed_gts(s: &str) -> Option<f32> {
    s.split_whitespace().next()?.parse::<f32>().ok()
}

fn read_pcie_link(pci_dir: &str) -> Option<PcieLink> {
    let speed_of = |file: &str| {
        read_trimmed(format!("{}/{}", pci_dir, file))
            .map(|s| s.trim_end_matches(" PCIe").to_string())
    };
    let width_of = |file: &str| {
        read_trimmed(format!("{}/{}", pci_dir, file)).and_then(|s| s.parse::<u8>().ok())
    };
    let speed = speed_of("current_link_speed")?;
    let width = width_of("current_link_width")?;
    let max_speed = speed_of("max_link_speed").unwrap_or_else(|| speed.clone());
    let max_width = width_of("max_link_width").unwrap_or(width);
    let slower = match (link_speed_gts(&speed), link_speed_gts(&max_speed)) {
        (Some(cur), Some(max)) => cur + 0.05 < max,
        _ => false,
    };
    Some(PcieLink {
        degraded: slower || width < max_width,
        speed,
        width,
        max_speed,
        max_width,
    })
}

type SlowFacts = (Option<f32>, Option<PcieLink>);

/// Read an NVMe drive's Composite temperature and PCIe link now. The temperature read is an
/// admin command to the drive that takes 8-12 ms of wall time on the Ventuno Q.
fn read_nvme_facts(d: &StaticDrive) -> SlowFacts {
    let temp_c = d
        .temp_path
        .as_ref()
        .and_then(|p| read_trimmed(p.clone()))
        .and_then(|v| v.parse::<f32>().ok())
        .map(|m| (m / 100.0).round() / 10.0);
    let link = d.pci_dir.as_deref().and_then(read_pcie_link);
    (temp_c, link)
}

/// Latest NVMe facts per device, written by the `ventop-nvme` thread every 10 s.
static NVME_FACTS: Mutex<Option<HashMap<String, SlowFacts>>> = Mutex::new(None);
const NVME_REFRESH: Duration = Duration::from_secs(10);

/// Start the thread that refreshes NVMe temperature and link every 10 s (user decision
/// 2026-12-17), so the 8-12 ms temperature read never stalls a tick.
fn start_nvme_refresher(drives: &'static [StaticDrive]) {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        if !drives.iter().any(|d| d.kind == "nvme") {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("ventop-nvme".to_string())
            .spawn(move || loop {
                std::thread::sleep(NVME_REFRESH);
                for d in drives.iter().filter(|d| d.kind == "nvme") {
                    let facts = read_nvme_facts(d);
                    NVME_FACTS
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get_or_insert_with(HashMap::new)
                        .insert(d.device.clone(), facts);
                }
            });
    });
}

/// NVMe temperature and link: the refresher's latest value; read in place only on the first tick
/// (so `--oneshot` has one) and under a fixture root.
fn nvme_slow_facts(d: &StaticDrive) -> SlowFacts {
    if !is_default_sysfs_root() {
        return read_nvme_facts(d);
    }
    let mut guard = NVME_FACTS.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    if let Some(facts) = cache.get(&d.device) {
        return facts.clone();
    }
    let fresh = prof::time("storage.nvme_first", || read_nvme_facts(d));
    cache.insert(d.device.clone(), fresh.clone());
    fresh
}

fn discover_drives(block_dir: &std::path::Path) -> Vec<StaticDrive> {
    let mut names: Vec<String> = fs::read_dir(block_dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| is_drive_name(n))
                .collect()
        })
        .unwrap_or_default();
    names.sort();

    names
        .into_iter()
        .filter_map(|device| {
            let dev_path = format!("/sys/block/{}", device);
            if read_trimmed(format!("{}/removable", dev_path)).as_deref() == Some("1") {
                return None;
            }
            let capacity_bytes = read_trimmed(format!("{}/size", dev_path))
                .and_then(|s| s.parse::<u64>().ok())
                .map(|sectors| sectors.saturating_mul(512))
                .unwrap_or(0);
            if capacity_bytes == 0 {
                return None;
            }
            let (kind, model) = if device.starts_with("mmcblk") {
                let kind = match read_trimmed(format!("{}/device/type", dev_path)).as_deref() {
                    Some("SD") => "sd",
                    _ => "emmc",
                };
                (kind, read_trimmed(format!("{}/device/name", dev_path)))
            } else {
                let kind = if device.starts_with("nvme") {
                    "nvme"
                } else if device.starts_with("vd") {
                    "virtio"
                } else {
                    "disk"
                };
                (kind, read_trimmed(format!("{}/device/model", dev_path)))
            };
            let (firmware, temp_path, temp_max_c, temp_crit_c, pci_dir) = if kind == "nvme" {
                let hwmon = find_hwmon_dir(&format!("{}/device", dev_path));
                let milli_c = |file: &str| {
                    hwmon
                        .as_ref()
                        .and_then(|h| read_trimmed(format!("{}/{}", h, file)))
                        .and_then(|v| v.parse::<f32>().ok())
                        .map(|m| m / 1000.0)
                };
                (
                    read_trimmed(format!("{}/device/firmware_rev", dev_path)),
                    hwmon.as_ref().map(|h| format!("{}/temp1_input", h)),
                    milli_c("temp1_max"),
                    milli_c("temp1_crit"),
                    Some(format!("{}/device/device", dev_path)),
                )
            } else {
                (None, None, None, None, None)
            };
            Some(StaticDrive {
                stat_path: format!("{}/stat", dev_path),
                device,
                kind,
                model,
                capacity_bytes,
                firmware,
                temp_path,
                temp_max_c,
                temp_crit_c,
                pci_dir,
            })
        })
        .collect()
}

fn discover_static_storage_info() -> StaticStorageDeviceInfo {
    let block_dir = resolve_sysfs_path("/sys/block");
    let candidates = ["mmcblk0", "nvme0n1", "sda", "vda"];
    let mut chosen_dev = None;

    for cand in &candidates {
        let p = block_dir.join(cand);
        if p.exists() {
            chosen_dev = Some(cand.to_string());
            break;
        }
    }

    if chosen_dev.is_none() {
        if let Ok(entries) = fs::read_dir(&block_dir) {
            let mut names: Vec<String> = entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| {
                    (n.starts_with("mmcblk") && !n.contains("boot") && !n.contains("rpmb"))
                        || n.starts_with("nvme")
                        || n.starts_with("sd")
                })
                .collect();
            names.sort();
            chosen_dev = names.into_iter().next();
        }
    }

    let primary_device = chosen_dev.unwrap_or_else(|| "mmcblk0".to_string());
    let dev_path = format!("/sys/block/{}", primary_device);

    let device_capacity_bytes =
        fs::read_to_string(resolve_sysfs_path(format!("{}/size", dev_path)))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|sectors| sectors.saturating_mul(512))
            .unwrap_or(0);

    let emmc_life_time =
        fs::read_to_string(resolve_sysfs_path(format!("{}/device/life_time", dev_path)))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

    let emmc_pre_eol_info = fs::read_to_string(resolve_sysfs_path(format!(
        "{}/device/pre_eol_info",
        dev_path
    )))
    .ok()
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty());

    StaticStorageDeviceInfo {
        primary_device,
        stat_path: format!("{}/stat", dev_path),
        device_capacity_bytes,
        emmc_life_time,
        emmc_pre_eol_info,
        drives: discover_drives(&block_dir),
    }
}

/// One `/dev/` block mount from `/proc/mounts`: (partition basename, mount point, fs type).
type MountEntry = (String, String, String);

/// Undo the octal escapes `/proc/mounts` uses for space, tab, newline and backslash.
fn unescape_mount_field(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_string();
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            if let Some(v) = s
                .get(i + 1..i + 4)
                .and_then(|oct| u8::from_str_radix(oct, 8).ok())
            {
                out.push(v);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse `/proc/mounts` into block mounts (`/dev/...` sources), first mount per partition only
/// (later lines for the same partition are bind mounts).
fn parse_block_mounts(text: &str) -> Vec<MountEntry> {
    let mut out: Vec<MountEntry> = Vec::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let (Some(src), Some(mnt), Some(fs_type)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        let Some(partition) = src.strip_prefix("/dev/") else {
            continue;
        };
        if out.iter().any(|(p, _, _)| p == partition) {
            continue;
        }
        out.push((
            partition.to_string(),
            unescape_mount_field(mnt),
            fs_type.to_string(),
        ));
    }
    out
}

fn read_block_mounts() -> Vec<MountEntry> {
    read_cached_bytes_with("/proc/mounts", |bytes| {
        parse_block_mounts(&String::from_utf8_lossy(bytes))
    })
    .unwrap_or_default()
}

/// How long the parsed mount table is reused.
const MOUNTS_TTL: Duration = Duration::from_millis(15_000);

/// Block mounts, re-read every 15 s on the real root so a late mount (`/data` at about 18 s after
/// boot) shows up without a restart.
fn block_mounts() -> Vec<MountEntry> {
    if !is_default_sysfs_root() {
        return read_block_mounts();
    }
    static MOUNTS: Mutex<Option<(Vec<MountEntry>, Instant)>> = Mutex::new(None);
    let mut guard = MOUNTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((mounts, ts)) = guard.as_ref() {
        if tick_cache::is_fresh(*ts, Instant::now(), MOUNTS_TTL) {
            return mounts.clone();
        }
    }
    let fresh = prof::time("storage.mounts", read_block_mounts);
    *guard = Some((fresh.clone(), Instant::now()));
    fresh
}

/// How long `statvfs` results are reused: for `/`, and for every other mount.
const ROOT_STATVFS_TTL: Duration = Duration::from_millis(2000);
const MOUNT_STATVFS_TTL: Duration = Duration::from_millis(5000);

/// `statvfs` of a mount point, cached per mount point on the real root: 2 s for `/` (as before),
/// 5 s for the other mounts (`/data`, `/boot/efi`, `/var/persist`) to keep the tick cost down.
fn cached_statvfs(mount_point: &str) -> Option<(u64, u64, u64)> {
    if !is_default_sysfs_root() {
        return query_statvfs(mount_point);
    }
    type VfsBytesTuple = (u64, u64, u64);
    static VFS_CACHE: Mutex<Option<HashMap<String, (VfsBytesTuple, Instant)>>> = Mutex::new(None);
    let mut guard = VFS_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    if let Some((vals, ts)) = cache.get(mount_point) {
        let ttl = if mount_point == "/" {
            ROOT_STATVFS_TTL
        } else {
            MOUNT_STATVFS_TTL
        };
        if tick_cache::is_fresh(*ts, Instant::now(), ttl) {
            return Some(*vals);
        }
    }
    let fresh = prof::time("storage.statvfs", || query_statvfs(mount_point));
    if let Some(f) = fresh {
        cache.insert(mount_point.to_string(), (f, Instant::now()));
    }
    fresh
}

fn used_pct(total: u64, used: u64, avail: u64) -> f32 {
    if total > 0 {
        let denom = used.saturating_add(avail).max(1);
        (((used as f64 / denom as f64) * 100.0) * 10.0).round() as f32 / 10.0
    } else {
        0.0
    }
}

/// Counters and rates of one block device since its previous sample.
#[derive(Default, Clone, Copy)]
struct BlockIo {
    reads_completed: u64,
    writes_completed: u64,
    read_bytes_total: u64,
    write_bytes_total: u64,
    io_in_flight: u64,
    io_ticks_ms: u64,
    read_bytes_per_sec: f64,
    write_bytes_per_sec: f64,
    read_iops: f64,
    write_iops: f64,
    util_pct: f32,
}

fn sample_block_io(
    device: &str,
    stat_path: &str,
    now: Instant,
    tracker: &mut HashMap<String, PrevBlockStat>,
) -> BlockIo {
    let (
        reads_completed,
        writes_completed,
        read_bytes_total,
        write_bytes_total,
        io_in_flight,
        io_ticks_ms,
    ) = read_cached_bytes_with(stat_path, |bytes| {
        std::str::from_utf8(bytes)
            .ok()
            .and_then(parse_block_stat_line)
    })
    .ok()
    .flatten()
    .unwrap_or((0, 0, 0, 0, 0, 0));

    let mut io = BlockIo {
        reads_completed,
        writes_completed,
        read_bytes_total,
        write_bytes_total,
        io_in_flight,
        io_ticks_ms,
        ..BlockIo::default()
    };

    if let Some(prev) = tracker.get(device) {
        let elapsed = now.duration_since(prev.timestamp).as_secs_f64();
        if elapsed >= 0.02 {
            let dr_bytes = read_bytes_total.saturating_sub(prev.read_bytes);
            let dw_bytes = write_bytes_total.saturating_sub(prev.write_bytes);
            let dr_ops = reads_completed.saturating_sub(prev.reads_completed);
            let dw_ops = writes_completed.saturating_sub(prev.writes_completed);
            let dticks_ms = io_ticks_ms.saturating_sub(prev.io_ticks_ms);

            io.read_bytes_per_sec = ((dr_bytes as f64 / elapsed) * 10.0).round() / 10.0;
            io.write_bytes_per_sec = ((dw_bytes as f64 / elapsed) * 10.0).round() / 10.0;
            io.read_iops = ((dr_ops as f64 / elapsed) * 10.0).round() / 10.0;
            io.write_iops = ((dw_ops as f64 / elapsed) * 10.0).round() / 10.0;

            let elapsed_ms = elapsed * 1000.0;
            let raw_util = ((dticks_ms as f64 / elapsed_ms) * 100.0).clamp(0.0, 100.0);
            io.util_pct = ((raw_util * 10.0).round() / 10.0) as f32;
        }
    }

    tracker.insert(
        device.to_string(),
        PrevBlockStat {
            reads_completed,
            writes_completed,
            read_bytes: read_bytes_total,
            write_bytes: write_bytes_total,
            io_ticks_ms,
            timestamp: now,
        },
    );
    io
}

/// Discover primary built-in block drive (`mmcblk0`, `nvme0n1`, `sda`) and collect capacity & I/O rates,
/// plus every built-in drive with its mounted filesystems in `drives`.
pub fn get_storage_snapshot() -> StorageSnapshot {
    let owned_info;
    let info: &StaticStorageDeviceInfo = if is_default_sysfs_root() {
        static INFO: OnceLock<StaticStorageDeviceInfo> = OnceLock::new();
        let info = INFO.get_or_init(discover_static_storage_info);
        start_nvme_refresher(&info.drives);
        info
    } else {
        owned_info = discover_static_storage_info();
        &owned_info
    };

    let primary_device = info.primary_device.as_str();
    let device_capacity_bytes = info.device_capacity_bytes;

    let (root_total_bytes, root_used_bytes, root_available_bytes) =
        cached_statvfs("/").unwrap_or((device_capacity_bytes, 0, device_capacity_bytes));
    let root_used_pct = used_pct(root_total_bytes, root_used_bytes, root_available_bytes);

    let mounts = if info.drives.is_empty() {
        Vec::new()
    } else {
        block_mounts()
    };

    let now = Instant::now();
    let (primary, drives) = {
        let mut guard = PREV_STORAGE_TRACKER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tracker = guard.get_or_insert_with(HashMap::new);

        let mut primary = None;
        let mut drives = Vec::with_capacity(info.drives.len());
        for d in &info.drives {
            let io = sample_block_io(&d.device, &d.stat_path, now, tracker);
            if d.device == primary_device {
                primary = Some(io);
            }
            let mut drive_mounts: Vec<DriveMount> = mounts
                .iter()
                .filter(|(part, _, _)| partition_of(part, &d.device))
                .map(|(part, mnt, fs_type)| {
                    let (total, used, avail) = cached_statvfs(mnt).unwrap_or((0, 0, 0));
                    DriveMount {
                        mount_point: mnt.clone(),
                        partition: part.clone(),
                        fs_type: fs_type.clone(),
                        total_bytes: total,
                        used_bytes: used,
                        available_bytes: avail,
                        used_pct: used_pct(total, used, avail),
                    }
                })
                .collect();
            drive_mounts.sort_by_key(|m| std::cmp::Reverse(m.total_bytes));
            let (temp_c, pcie_link) = if d.kind == "nvme" {
                nvme_slow_facts(d)
            } else {
                (None, None)
            };
            drives.push(DriveSnapshot {
                device: d.device.clone(),
                kind: d.kind.to_string(),
                model: d.model.clone(),
                capacity_bytes: d.capacity_bytes,
                mounts: drive_mounts,
                read_bytes_per_sec: io.read_bytes_per_sec,
                write_bytes_per_sec: io.write_bytes_per_sec,
                read_iops: io.read_iops,
                write_iops: io.write_iops,
                util_pct: io.util_pct,
                firmware: d.firmware.clone(),
                temp_c,
                temp_max_c: d.temp_max_c,
                temp_crit_c: d.temp_crit_c,
                pcie_link,
            });
        }
        let primary = primary
            .unwrap_or_else(|| sample_block_io(primary_device, &info.stat_path, now, tracker));
        (primary, drives)
    };

    StorageSnapshot {
        primary_device: primary_device.to_string(),
        device_capacity_bytes,
        root_total_bytes,
        root_used_bytes,
        root_available_bytes,
        root_used_pct,
        emmc_life_time: info.emmc_life_time.clone(),
        emmc_pre_eol_info: info.emmc_pre_eol_info.clone(),
        reads_completed: primary.reads_completed,
        writes_completed: primary.writes_completed,
        read_bytes_total: primary.read_bytes_total,
        write_bytes_total: primary.write_bytes_total,
        io_in_flight: primary.io_in_flight,
        io_ticks_ms: primary.io_ticks_ms,
        read_bytes_per_sec: primary.read_bytes_per_sec,
        write_bytes_per_sec: primary.write_bytes_per_sec,
        read_iops: primary.read_iops,
        write_iops: primary.write_iops,
        util_pct: primary.util_pct,
        drives,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_cache::EnvGuard;

    #[test]
    fn test_parse_block_stat_line_ventuno_mmcblk0() {
        let line =
            "   50738    12596  5010847    59881    13215    15642   336778    31172        0    31625    92510      158   240240     1008      260      447\n";
        let (r_ops, w_ops, r_bytes, w_bytes, in_flight, io_ticks) =
            parse_block_stat_line(line).expect("should parse mmcblk0/stat");
        assert_eq!(r_ops, 50738);
        assert_eq!(w_ops, 13215);
        assert_eq!(r_bytes, 5010847 * 512);
        assert_eq!(w_bytes, 336778 * 512);
        assert_eq!(in_flight, 0);
        assert_eq!(io_ticks, 31625);
    }

    #[test]
    fn test_storage_snapshot_mmcblk0_and_delta_io() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_storage_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);

        let mmc_dir = temp_dir.join("sys/block/mmcblk0/device");
        fs::create_dir_all(&mmc_dir).unwrap();

        fs::write(temp_dir.join("sys/block/mmcblk0/size"), "124321792\n").unwrap();
        fs::write(mmc_dir.join("life_time"), "0x01 0x01\n").unwrap();
        fs::write(mmc_dir.join("pre_eol_info"), "0x01\n").unwrap();
        fs::write(
            temp_dir.join("sys/block/root_statvfs_mock"),
            "58945257472 50487377920 5877248000\n",
        )
        .unwrap();
        fs::write(
            temp_dir.join("sys/block/mmcblk0/stat"),
            "50000 1000 100000 1000 10000 500 20000 500 0 1000 1500\n",
        )
        .unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        reset_storage_tracker();

        let s1 = get_storage_snapshot();
        assert_eq!(s1.primary_device, "mmcblk0");
        assert_eq!(s1.device_capacity_bytes, 63_652_757_504);
        assert_eq!(s1.emmc_life_time.as_deref(), Some("0x01 0x01"));
        assert!((s1.root_used_pct - 89.6).abs() < 1.0);

        std::thread::sleep(Duration::from_millis(50));
        fs::write(
            temp_dir.join("sys/block/mmcblk0/stat"),
            "50100 1000 120000 1020 10050 500 30000 520 2 1025 1540\n",
        )
        .unwrap();
        let s2 = get_storage_snapshot();
        assert!(s2.read_bytes_per_sec > 0.0);
        assert!(s2.write_bytes_per_sec > 0.0);
        assert!(s2.read_iops > 0.0);
        assert!(s2.write_iops > 0.0);
        assert!(s2.util_pct > 0.0);

        drop(_guard);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_is_drive_name() {
        for ok in [
            "mmcblk0", "mmcblk1", "nvme0n1", "nvme1n2", "sda", "sdab", "vda",
        ] {
            assert!(is_drive_name(ok), "{ok}");
        }
        for no in [
            "mmcblk0boot0",
            "mmcblk0rpmb",
            "mmcblk0p71",
            "nvme0n1p1",
            "nvme0c0n1",
            "nvme0",
            "sda1",
            "loop0",
            "zram0",
            "dm-0",
        ] {
            assert!(!is_drive_name(no), "{no}");
        }
    }

    #[test]
    fn test_partition_of() {
        assert!(partition_of("mmcblk0p71", "mmcblk0"));
        assert!(partition_of("nvme0n1p1", "nvme0n1"));
        assert!(partition_of("nvme0n1", "nvme0n1"));
        assert!(partition_of("sda1", "sda"));
        assert!(!partition_of("mmcblk0boot0", "mmcblk0"));
        assert!(!partition_of("nvme0n10p1", "nvme0n1"));
        assert!(!partition_of("sdab1", "sda"));
        assert!(!partition_of("mmcblk01", "mmcblk0"));
    }

    #[test]
    fn test_parse_block_mounts_ventuno_lines() {
        let text = "/dev/mmcblk0p71 / ext4 rw,relatime,discard 0 0\n\
                    proc /proc proc rw 0 0\n\
                    /dev/loop0 /snap/bare/5 squashfs ro 0 0\n\
                    /dev/mmcblk0p69 /boot/efi vfat rw 0 0\n\
                    /dev/nvme0n1p1 /data ext4 rw,noatime 0 0\n\
                    /dev/nvme0n1p1 /srv/bind ext4 rw,noatime 0 0\n\
                    /dev/sda1 /media/usb\\040stick vfat rw 0 0\n";
        let m = parse_block_mounts(text);
        let pairs: Vec<(&str, &str)> = m
            .iter()
            .map(|(p, mnt, _)| (p.as_str(), mnt.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("mmcblk0p71", "/"),
                ("loop0", "/snap/bare/5"),
                ("mmcblk0p69", "/boot/efi"),
                ("nvme0n1p1", "/data"),
                ("sda1", "/media/usb stick"),
            ]
        );
        assert_eq!(m[3].2, "ext4");
    }

    #[test]
    fn test_storage_snapshot_emmc_and_nvme_drives() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_storage_drives_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        let block = temp_dir.join("sys/block");
        for (dev, sectors, stat) in [
            ("mmcblk0", "124321792", "1000 0 2000 0 500 0 4000 0 0 100 0"),
            ("nvme0n1", "976773168", "600 0 20000 0 20 0 600 0 0 200 0"),
            ("mmcblk0boot0", "8192", "0 0 0 0 0 0 0 0 0 0 0"),
            ("loop0", "1000", "0 0 0 0 0 0 0 0 0 0 0"),
        ] {
            fs::create_dir_all(block.join(dev).join("device")).unwrap();
            fs::write(block.join(dev).join("size"), format!("{sectors}\n")).unwrap();
            fs::write(block.join(dev).join("stat"), format!("{stat}\n")).unwrap();
            fs::write(block.join(dev).join("removable"), "0\n").unwrap();
        }
        fs::write(block.join("mmcblk0/device/type"), "MMC\n").unwrap();
        fs::write(block.join("mmcblk0/device/name"), "0WM20F\n").unwrap();
        fs::write(
            block.join("nvme0n1/device/model"),
            "Viper VP4000M 500GB                     \n",
        )
        .unwrap();
        let hwmon = block.join("nvme0n1/device/hwmon3");
        fs::create_dir_all(&hwmon).unwrap();
        fs::write(hwmon.join("temp1_input"), "40850\n").unwrap();
        fs::write(hwmon.join("temp1_max"), "89850\n").unwrap();
        fs::write(hwmon.join("temp1_crit"), "94850\n").unwrap();
        fs::write(block.join("nvme0n1/device/firmware_rev"), "SVN27440\n").unwrap();
        let pci = block.join("nvme0n1/device/device");
        fs::create_dir_all(&pci).unwrap();
        fs::write(pci.join("current_link_speed"), "16.0 GT/s PCIe\n").unwrap();
        fs::write(pci.join("current_link_width"), "1\n").unwrap();
        fs::write(pci.join("max_link_speed"), "16.0 GT/s PCIe\n").unwrap();
        fs::write(pci.join("max_link_width"), "4\n").unwrap();
        fs::write(
            block.join("statvfs_mock"),
            "/ 58945257472 36200000000 19700000000\n\
             /boot/efi 535805952 6000000 529805952\n\
             /data 491012399104 57344 466000000000\n",
        )
        .unwrap();
        fs::create_dir_all(temp_dir.join("proc")).unwrap();
        fs::write(
            temp_dir.join("proc/mounts"),
            "/dev/mmcblk0p71 / ext4 rw 0 0\n\
             /dev/mmcblk0p69 /boot/efi vfat rw 0 0\n\
             /dev/nvme0n1p1 /data ext4 rw,noatime 0 0\n",
        )
        .unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        reset_storage_tracker();

        let s1 = get_storage_snapshot();
        assert_eq!(s1.primary_device, "mmcblk0");
        assert!(
            (s1.root_used_pct - 64.8).abs() < 0.1,
            "{}",
            s1.root_used_pct
        );
        let names: Vec<&str> = s1.drives.iter().map(|d| d.device.as_str()).collect();
        assert_eq!(names, vec!["mmcblk0", "nvme0n1"]);

        let emmc = &s1.drives[0];
        assert_eq!(emmc.kind, "emmc");
        assert_eq!(emmc.model.as_deref(), Some("0WM20F"));
        assert_eq!(emmc.capacity_bytes, 124_321_792 * 512);
        let emmc_mounts: Vec<&str> = emmc.mounts.iter().map(|m| m.mount_point.as_str()).collect();
        assert_eq!(emmc_mounts, vec!["/", "/boot/efi"]);

        let nvme = &s1.drives[1];
        assert_eq!(nvme.kind, "nvme");
        assert_eq!(nvme.model.as_deref(), Some("Viper VP4000M 500GB"));
        assert_eq!(nvme.capacity_bytes, 976_773_168 * 512);
        assert_eq!(nvme.mounts.len(), 1);
        assert_eq!(nvme.mounts[0].mount_point, "/data");
        assert_eq!(nvme.mounts[0].partition, "nvme0n1p1");
        assert_eq!(nvme.mounts[0].total_bytes, 491_012_399_104);
        assert!(nvme.mounts[0].used_pct < 0.1);
        assert_eq!(nvme.read_bytes_per_sec, 0.0);
        assert_eq!(nvme.firmware.as_deref(), Some("SVN27440"));
        assert_eq!(nvme.temp_c, Some(40.9));
        assert_eq!(nvme.temp_max_c, Some(89.85));
        assert_eq!(nvme.temp_crit_c, Some(94.85));
        let link = nvme.pcie_link.as_ref().expect("NVMe PCIe link");
        assert_eq!(link.speed, "16.0 GT/s");
        assert_eq!((link.width, link.max_width), (1, 4));
        assert!(link.degraded);
        assert!(emmc.temp_c.is_none() && emmc.pcie_link.is_none() && emmc.firmware.is_none());

        std::thread::sleep(Duration::from_millis(50));
        fs::write(
            block.join("nvme0n1/stat"),
            "700 0 40000 0 30 0 2600 0 0 230 0\n",
        )
        .unwrap();
        let s2 = get_storage_snapshot();
        let nvme = &s2.drives[1];
        assert!(nvme.read_bytes_per_sec > 0.0);
        assert!(nvme.write_bytes_per_sec > 0.0);
        assert!(nvme.read_iops > 0.0);
        assert!(nvme.util_pct > 0.0);
        // The eMMC counters did not move, and the flat fields follow the eMMC.
        assert_eq!(s2.drives[0].read_bytes_per_sec, 0.0);
        assert_eq!(s2.read_bytes_per_sec, 0.0);

        drop(_guard);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_read_pcie_link_full_and_slower_speed() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_storage_pcie_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        let pci = temp_dir.join("sys/pci");
        fs::create_dir_all(&pci).unwrap();
        fs::write(pci.join("current_link_speed"), "16.0 GT/s PCIe\n").unwrap();
        fs::write(pci.join("current_link_width"), "4\n").unwrap();
        fs::write(pci.join("max_link_speed"), "16.0 GT/s PCIe\n").unwrap();
        fs::write(pci.join("max_link_width"), "4\n").unwrap();
        let _guard = EnvGuard::set_root(&temp_dir);

        let full = read_pcie_link("/sys/pci").expect("link");
        assert!(!full.degraded);
        fs::write(pci.join("current_link_speed"), "8.0 GT/s PCIe\n").unwrap();
        let slower = read_pcie_link("/sys/pci").expect("link");
        assert!(slower.degraded);
        assert_eq!(slower.speed, "8.0 GT/s");

        drop(_guard);
        let _ = fs::remove_dir_all(&temp_dir);
    }
}
