// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use crate::file_cache::resolve_sysfs_path;
use edgetop_core::file_cache::read_cached_bytes_with;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::sync::Mutex;
use std::time::Instant;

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

fn query_root_statvfs() -> Option<(u64, u64, u64)> {
    // Allow mock fixture override via /sys/block/root_statvfs_mock (`total used avail`)
    let mock_path = resolve_sysfs_path("/sys/block/root_statvfs_mock");
    if mock_path.exists() {
        if let Ok(content) = fs::read_to_string(&mock_path) {
            let parts: Vec<&str> = content.split_whitespace().collect();
            if parts.len() >= 3 {
                if let (Ok(tot), Ok(used), Ok(avail)) = (
                    parts[0].parse::<u64>(),
                    parts[1].parse::<u64>(),
                    parts[2].parse::<u64>(),
                ) {
                    return Some((tot, used, avail));
                }
            }
        }
    }

    #[cfg(unix)]
    {
        use std::ffi::CString;
        let root_c = CString::new("/").ok()?;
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
    }
}

/// Discover primary built-in block drive (`mmcblk0`, `nvme0n1`, `sda`) and collect capacity & I/O rates
pub fn get_storage_snapshot() -> StorageSnapshot {
    let owned_info;
    let info: &StaticStorageDeviceInfo = if crate::file_cache::is_default_sysfs_root() {
        static INFO: std::sync::OnceLock<StaticStorageDeviceInfo> = std::sync::OnceLock::new();
        INFO.get_or_init(discover_static_storage_info)
    } else {
        owned_info = discover_static_storage_info();
        &owned_info
    };

    let primary_device = info.primary_device.as_str();
    let stat_path = info.stat_path.as_str();
    let device_capacity_bytes = info.device_capacity_bytes;

    let vfs_tuple = if crate::file_cache::is_default_sysfs_root() {
        type VfsBytesTuple = (u64, u64, u64);
        static VFS_CACHE: Mutex<Option<(VfsBytesTuple, Instant)>> = Mutex::new(None);
        let mut guard = VFS_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((vals, ts)) = *guard {
            if ts.elapsed().as_millis() < 2000 {
                Some(vals)
            } else {
                let fresh = edgetop_core::prof::time("storage.statvfs", query_root_statvfs);
                if let Some(f) = fresh {
                    *guard = Some((f, Instant::now()));
                }
                fresh
            }
        } else {
            let fresh = query_root_statvfs();
            if let Some(f) = fresh {
                *guard = Some((f, Instant::now()));
            }
            fresh
        }
    } else {
        query_root_statvfs()
    };

    let (root_total_bytes, root_used_bytes, root_available_bytes) =
        vfs_tuple.unwrap_or((device_capacity_bytes, 0, device_capacity_bytes));

    let root_used_pct = if root_total_bytes > 0 {
        let denom = root_used_bytes.saturating_add(root_available_bytes).max(1);
        (((root_used_bytes as f64 / denom as f64) * 100.0) * 10.0).round() as f32 / 10.0
    } else {
        0.0
    };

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

    let now = Instant::now();
    let mut read_bytes_per_sec = 0.0;
    let mut write_bytes_per_sec = 0.0;
    let mut read_iops = 0.0;
    let mut write_iops = 0.0;
    let mut util_pct = 0.0f32;

    {
        let mut guard = PREV_STORAGE_TRACKER
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tracker = guard.get_or_insert_with(HashMap::new);

        if let Some(prev) = tracker.get(primary_device) {
            let elapsed = now.duration_since(prev.timestamp).as_secs_f64();
            if elapsed >= 0.02 {
                let dr_bytes = read_bytes_total.saturating_sub(prev.read_bytes);
                let dw_bytes = write_bytes_total.saturating_sub(prev.write_bytes);
                let dr_ops = reads_completed.saturating_sub(prev.reads_completed);
                let dw_ops = writes_completed.saturating_sub(prev.writes_completed);
                let dticks_ms = io_ticks_ms.saturating_sub(prev.io_ticks_ms);

                read_bytes_per_sec = ((dr_bytes as f64 / elapsed) * 10.0).round() / 10.0;
                write_bytes_per_sec = ((dw_bytes as f64 / elapsed) * 10.0).round() / 10.0;
                read_iops = ((dr_ops as f64 / elapsed) * 10.0).round() / 10.0;
                write_iops = ((dw_ops as f64 / elapsed) * 10.0).round() / 10.0;

                let elapsed_ms = elapsed * 1000.0;
                let raw_util = ((dticks_ms as f64 / elapsed_ms) * 100.0).clamp(0.0, 100.0);
                util_pct = ((raw_util * 10.0).round() / 10.0) as f32;
            }
        }

        tracker.insert(
            primary_device.to_string(),
            PrevBlockStat {
                reads_completed,
                writes_completed,
                read_bytes: read_bytes_total,
                write_bytes: write_bytes_total,
                io_ticks_ms,
                timestamp: now,
            },
        );
    }

    StorageSnapshot {
        primary_device: primary_device.to_string(),
        device_capacity_bytes,
        root_total_bytes,
        root_used_bytes,
        root_available_bytes,
        root_used_pct,
        emmc_life_time: info.emmc_life_time.clone(),
        emmc_pre_eol_info: info.emmc_pre_eol_info.clone(),
        reads_completed,
        writes_completed,
        read_bytes_total,
        write_bytes_total,
        io_in_flight,
        io_ticks_ms,
        read_bytes_per_sec,
        write_bytes_per_sec,
        read_iops,
        write_iops,
        util_pct,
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
        let _ = std::fs::remove_dir_all(&temp_dir);

        let mmc_dir = temp_dir.join("sys/block/mmcblk0/device");
        std::fs::create_dir_all(&mmc_dir).unwrap();

        std::fs::write(temp_dir.join("sys/block/mmcblk0/size"), "124321792\n").unwrap();
        std::fs::write(mmc_dir.join("life_time"), "0x01 0x01\n").unwrap();
        std::fs::write(mmc_dir.join("pre_eol_info"), "0x01\n").unwrap();
        std::fs::write(
            temp_dir.join("sys/block/root_statvfs_mock"),
            "58945257472 50487377920 5877248000\n",
        )
        .unwrap();
        std::fs::write(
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

        std::thread::sleep(std::time::Duration::from_millis(50));
        std::fs::write(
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
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
