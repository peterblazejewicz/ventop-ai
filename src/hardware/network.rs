// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use crate::file_cache::{
    is_default_sysfs_root, read_cached_bytes_with, read_cached_file, read_cached_u64,
    resolve_sysfs_path,
};
use crate::tick_cache;
use edgetop_core::prof;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::SplitWhitespace;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Telemetry for an individual Ethernet or WLAN network interface
#[derive(Debug, Clone, Serialize, Default)]
pub struct NetInterfaceMetrics {
    pub name: String,
    pub kind: &'static str, // "ethernet" or "wlan"
    pub is_up: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_mbps: Option<u32>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_packets: u64,
    pub tx_packets: u64,
    pub rx_errors: u64,
    pub tx_errors: u64,
    pub rx_dropped: u64,
    pub tx_dropped: u64,
    pub rx_bytes_per_sec: f64,
    pub tx_bytes_per_sec: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_quality: Option<u32>, // e.g. 57 (out of 70) from /proc/net/wireless
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signal_dbm: Option<i32>, // e.g. -53 dBm from /proc/net/wireless
    #[serde(skip_serializing_if = "Option::is_none")]
    pub noise_dbm: Option<i32>, // e.g. -256 dBm from /proc/net/wireless
}

/// Consolidated network telemetry across Ethernet (end0/eth*) and WLAN (wlp*/wlan*)
#[derive(Debug, Clone, Serialize, Default)]
pub struct NetworkSnapshot {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ethernet: Option<NetInterfaceMetrics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wlan: Option<NetInterfaceMetrics>,
    pub interfaces: Vec<NetInterfaceMetrics>,
}

#[derive(Clone, Copy)]
struct PrevNetBytes {
    rx_bytes: u64,
    tx_bytes: u64,
    timestamp: Instant,
}

static PREV_NET_TRACKER: Mutex<Option<HashMap<String, PrevNetBytes>>> = Mutex::new(None);

/// Reset network transfer rate state (useful for deterministic fixture tests)
pub fn reset_network_tracker() {
    let mut guard = PREV_NET_TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    *guard = None;
}

/// Parse `/proc/net/wireless` content into a map of `iface_name -> (link_quality, signal_dbm, noise_dbm)`
pub fn parse_proc_net_wireless(content: &str) -> HashMap<String, (u32, i32, i32)> {
    let mut map = HashMap::new();
    for line in content.lines() {
        let Some((iface_part, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface_part.trim();
        if iface.is_empty() || iface.contains("Inter-") || iface.contains("face") {
            continue;
        }
        let mut cols = rest.split_whitespace();
        let _status = cols.next();
        if let (Some(c1), Some(c2), Some(c3)) = (cols.next(), cols.next(), cols.next()) {
            let link_str = c1.trim_end_matches('.');
            let level_str = c2.trim_end_matches('.');
            let noise_str = c3.trim_end_matches('.');
            let link = link_str
                .parse::<f32>()
                .map(|v| v.round() as u32)
                .unwrap_or(0);
            let level = level_str
                .parse::<f32>()
                .map(|v| v.round() as i32)
                .unwrap_or(0);
            let noise = noise_str
                .parse::<f32>()
                .map(|v| v.round() as i32)
                .unwrap_or(0);
            map.insert(iface.to_string(), (link, level, noise));
        }
    }
    map
}

type NetDevStatsTuple = (u64, u64, u64, u64, u64, u64, u64, u64);

fn parse_proc_net_dev(
    content: &str,
    discovered: &[(String, &'static str, PathBuf)],
) -> HashMap<String, NetDevStatsTuple> {
    let mut map = HashMap::with_capacity(discovered.len());
    for line in content.lines() {
        let Some((iface_part, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface_part.trim();
        if iface.is_empty() || !discovered.iter().any(|(n, _, _)| n == iface) {
            continue;
        }
        let mut cols = rest.split_whitespace();
        // The next column as a number; a missing or unparsable column reads as 0.
        let next_u64 = |cols: &mut SplitWhitespace| -> u64 {
            cols.next().and_then(|s| s.parse().ok()).unwrap_or(0)
        };
        let rx_bytes = next_u64(&mut cols);
        let rx_packets = next_u64(&mut cols);
        let rx_errors = next_u64(&mut cols);
        let rx_dropped = next_u64(&mut cols);
        let _ = cols.next(); // fifo
        let _ = cols.next(); // frame
        let _ = cols.next(); // compressed
        let _ = cols.next(); // multicast
        let tx_bytes = next_u64(&mut cols);
        let tx_packets = next_u64(&mut cols);
        let tx_errors = next_u64(&mut cols);
        let Some(tx_dropped_str) = cols.next() else {
            continue;
        };
        let tx_dropped = tx_dropped_str.parse().unwrap_or(0);
        map.insert(
            iface.to_string(),
            (
                rx_bytes, tx_bytes, rx_packets, tx_packets, rx_errors, tx_errors, rx_dropped,
                tx_dropped,
            ),
        );
    }
    map
}

/// Link state from sysfs: whether `operstate` is "up", and for Ethernet the `speed` in Mbps
/// (absent when the file is missing or not positive, as when the link is down).
fn read_link_state(path: &Path, is_eth: bool) -> (bool, Option<u32>) {
    let operstate = fs::read_to_string(path.join("operstate")).unwrap_or_default();
    let up = operstate.trim().eq_ignore_ascii_case("up");
    let speed = if is_eth {
        fs::read_to_string(path.join("speed"))
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok())
            .filter(|&v| v > 0)
            .map(|v| v as u32)
    } else {
        None
    };
    (up, speed)
}

fn read_u64_stat(path: &Path) -> u64 {
    read_cached_u64(&path.to_string_lossy()).unwrap_or(0)
}

fn discover_net_interfaces(
    wireless_map: &HashMap<String, (u32, i32, i32)>,
) -> Vec<(String, &'static str, PathBuf)> {
    let net_dir = resolve_sysfs_path("/sys/class/net");
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(&net_dir) {
        let mut sorted: Vec<_> = entries.flatten().collect();
        sorted.sort_by_key(|e| e.file_name());
        for entry in sorted {
            let name = entry.file_name().to_string_lossy().to_string();
            let name_lower = name.to_lowercase();
            let is_wlan = name_lower.starts_with("wl")
                || wireless_map.contains_key(&name)
                || entry.path().join("wireless").exists();
            let is_eth = !is_wlan
                && (name_lower.starts_with("end")
                    || name_lower.starts_with("eth")
                    || name_lower.starts_with("en"));
            if !is_wlan && !is_eth {
                continue;
            }
            let kind = if is_wlan { "wlan" } else { "ethernet" };
            out.push((name, kind, entry.path()));
        }
    }
    out
}

/// How long the list of discovered network interfaces is reused.
const IFACE_DISCOVERY_TTL: Duration = Duration::from_millis(5000);
/// How long an interface's operstate and speed are reused.
const LINK_STATE_TTL: Duration = Duration::from_millis(2000);

/// Collect Ethernet (`end0`/`eth*`/`en*`) and WLAN (`wlp*`/`wlan*`/`wl*`) telemetry
pub fn get_network_snapshot() -> NetworkSnapshot {
    let wireless_map = read_cached_bytes_with("/proc/net/wireless", |bytes| {
        std::str::from_utf8(bytes)
            .map(parse_proc_net_wireless)
            .unwrap_or_default()
    })
    .unwrap_or_default();

    let discovered = if is_default_sysfs_root() {
        type DiscoveredIface = (String, &'static str, PathBuf);
        static IFACE_CACHE: Mutex<Option<(Vec<DiscoveredIface>, Instant)>> = Mutex::new(None);
        let mut guard = IFACE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((ref list, ts)) = *guard {
            if tick_cache::is_fresh(ts, Instant::now(), IFACE_DISCOVERY_TTL) {
                list.clone()
            } else {
                let fresh = discover_net_interfaces(&wireless_map);
                *guard = Some((fresh.clone(), Instant::now()));
                fresh
            }
        } else {
            let fresh = discover_net_interfaces(&wireless_map);
            *guard = Some((fresh.clone(), Instant::now()));
            fresh
        }
    } else {
        discover_net_interfaces(&wireless_map)
    };

    let mut interfaces = Vec::with_capacity(discovered.len());
    let now = Instant::now();

    let net_dev_map = if is_default_sysfs_root() {
        read_cached_bytes_with("/proc/net/dev", |bytes| {
            std::str::from_utf8(bytes)
                .map(|s| parse_proc_net_dev(s, &discovered))
                .unwrap_or_default()
        })
        .unwrap_or_default()
    } else {
        HashMap::new()
    };

    let mut tracker_guard = PREV_NET_TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    let tracker = tracker_guard.get_or_insert_with(HashMap::new);

    for (name, kind, path) in discovered {
        let is_eth = kind == "ethernet";
        let (is_up, speed_mbps) = if is_default_sysfs_root() {
            type LinkStateMap = HashMap<String, ((bool, Option<u32>), Instant)>;
            static LINK_CACHE: Mutex<Option<LinkStateMap>> = Mutex::new(None);
            let mut lguard = LINK_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            let lmap = lguard.get_or_insert_with(HashMap::new);
            let cached = lmap
                .get(&name)
                .filter(|&&(_, ts)| tick_cache::is_fresh(ts, now, LINK_STATE_TTL))
                .map(|&(state, _)| state);
            if let Some(state) = cached {
                state
            } else {
                let _s = prof::section("network.link");
                let state = read_link_state(&path, is_eth);
                lmap.insert(name.clone(), (state, now));
                state
            }
        } else {
            let operstate =
                read_cached_file(&path.join("operstate").to_string_lossy()).unwrap_or_default();
            let up = operstate.trim().eq_ignore_ascii_case("up");
            let spd = if is_eth {
                read_cached_file(&path.join("speed").to_string_lossy())
                    .ok()
                    .and_then(|s| s.trim().parse::<i32>().ok())
                    .filter(|&v| v > 0)
                    .map(|v| v as u32)
            } else {
                None
            };
            (up, spd)
        };

        let (
            rx_bytes,
            tx_bytes,
            rx_packets,
            tx_packets,
            rx_errors,
            tx_errors,
            rx_dropped,
            tx_dropped,
        ) = if let Some(&stats_tuple) = net_dev_map.get(&name) {
            stats_tuple
        } else {
            let stats_dir = path.join("statistics");
            (
                read_u64_stat(&stats_dir.join("rx_bytes")),
                read_u64_stat(&stats_dir.join("tx_bytes")),
                read_u64_stat(&stats_dir.join("rx_packets")),
                read_u64_stat(&stats_dir.join("tx_packets")),
                read_u64_stat(&stats_dir.join("rx_errors")),
                read_u64_stat(&stats_dir.join("tx_errors")),
                read_u64_stat(&stats_dir.join("rx_dropped")),
                read_u64_stat(&stats_dir.join("tx_dropped")),
            )
        };

        let mut rx_bytes_per_sec = 0.0;
        let mut tx_bytes_per_sec = 0.0;

        if let Some(prev) = tracker.get(&name) {
            let elapsed = now.duration_since(prev.timestamp).as_secs_f64();
            if elapsed >= 0.02 {
                let drx = rx_bytes.saturating_sub(prev.rx_bytes);
                let dtx = tx_bytes.saturating_sub(prev.tx_bytes);
                rx_bytes_per_sec = ((drx as f64 / elapsed) * 10.0).round() / 10.0;
                tx_bytes_per_sec = ((dtx as f64 / elapsed) * 10.0).round() / 10.0;
            }
        }
        tracker.insert(
            name.clone(),
            PrevNetBytes {
                rx_bytes,
                tx_bytes,
                timestamp: now,
            },
        );

        let (link_quality, signal_dbm, noise_dbm) =
            if let Some(&(lq, sig, nse)) = wireless_map.get(&name) {
                (Some(lq), Some(sig), Some(nse))
            } else {
                (None, None, None)
            };

        interfaces.push(NetInterfaceMetrics {
            name,
            kind,
            is_up,
            speed_mbps,
            rx_bytes,
            tx_bytes,
            rx_packets,
            tx_packets,
            rx_errors,
            tx_errors,
            rx_dropped,
            tx_dropped,
            rx_bytes_per_sec,
            tx_bytes_per_sec,
            link_quality,
            signal_dbm,
            noise_dbm,
        });
    }

    let ethernet = interfaces
        .iter()
        .find(|i| i.kind == "ethernet" && i.is_up)
        .or_else(|| interfaces.iter().find(|i| i.kind == "ethernet"))
        .cloned();

    let wlan = interfaces
        .iter()
        .find(|i| i.kind == "wlan" && i.is_up)
        .or_else(|| interfaces.iter().find(|i| i.kind == "wlan"))
        .cloned();

    NetworkSnapshot {
        ethernet,
        wlan,
        interfaces,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_cache::EnvGuard;
    use std::time::Duration;

    #[test]
    fn test_parse_proc_net_wireless_ventuno_format() {
        let sample = "\
Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE
 face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22
wlp3s0: 0000   57.  -53. -256.       0      0      0      0     91        0\n";
        let map = parse_proc_net_wireless(sample);
        let &(link, level, noise) = map.get("wlp3s0").expect("should parse wlp3s0");
        assert_eq!(link, 57);
        assert_eq!(level, -53);
        assert_eq!(noise, -256);
    }

    #[test]
    fn test_parse_proc_net_dev_reads_each_column() {
        // Every column holds a different number, so a swapped column changes the result.
        let sample = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 901 902 903 904 905 906 907 908 909 910 911 912 913 914 915 916
  end0: 101 102 103 104 105 106 107 108 109 110 111 112 113 114 115 116
 wlan0: 201 202 bad 204 205 206 207 208 209 210 211 212 213 214 215 216
 short: 301 302 303 304 305 306 307 308 309 310 311\n";
        let discovered: Vec<(String, &'static str, PathBuf)> = ["end0", "wlan0", "short"]
            .iter()
            .map(|n| (n.to_string(), "ethernet", PathBuf::new()))
            .collect();
        let map = parse_proc_net_dev(sample, &discovered);

        // (rx_bytes, tx_bytes, rx_packets, tx_packets, rx_errors, tx_errors, rx_dropped,
        // tx_dropped); columns 5-8 of each direction (fifo, frame, ...) are not read.
        assert_eq!(map["end0"], (101, 109, 102, 110, 103, 111, 104, 112));
        // An unparsable column reads as 0.
        assert_eq!(map["wlan0"], (201, 209, 202, 210, 0, 211, 204, 212));
        // A line without the tx_dropped column is skipped, and so is an interface that was not
        // discovered.
        assert!(!map.contains_key("short"));
        assert!(!map.contains_key("lo"));
        assert_eq!(map.len(), 2);
    }

    #[test]
    fn test_read_link_state() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path();
        let write = |name: &str, value: &str| fs::write(path.join(name), value).unwrap();

        // No files: down, no speed.
        assert_eq!(read_link_state(path, true), (false, None));

        // operstate is compared without case; speed is read for Ethernet only.
        write("operstate", "up\n");
        write("speed", "1000\n");
        assert_eq!(read_link_state(path, true), (true, Some(1000)));
        assert_eq!(read_link_state(path, false), (true, None));
        write("operstate", "UP\n");
        assert_eq!(read_link_state(path, true), (true, Some(1000)));

        // A speed that is not positive (-1 when the link is down) or not a number is absent.
        write("operstate", "down\n");
        for speed in ["-1\n", "0\n", "unknown\n"] {
            write("speed", speed);
            assert_eq!(
                read_link_state(path, true),
                (false, None),
                "speed {speed:?}"
            );
        }
    }

    #[test]
    fn test_network_snapshot_ethernet_and_wlan_discovery_and_rates() {
        let temp_dir = std::env::temp_dir().join(format!("ventop_net_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);

        let end0 = temp_dir.join("sys/class/net/end0/statistics");
        let wlp3s0 = temp_dir.join("sys/class/net/wlp3s0/statistics");
        let proc_net = temp_dir.join("proc/net");
        fs::create_dir_all(&end0).unwrap();
        fs::create_dir_all(&wlp3s0).unwrap();
        fs::create_dir_all(&proc_net).unwrap();

        fs::write(temp_dir.join("sys/class/net/end0/operstate"), "up\n").unwrap();
        fs::write(temp_dir.join("sys/class/net/end0/speed"), "2500\n").unwrap();
        fs::write(end0.join("rx_bytes"), "100000\n").unwrap();
        fs::write(end0.join("tx_bytes"), "200000\n").unwrap();
        fs::write(end0.join("rx_packets"), "100\n").unwrap();
        fs::write(end0.join("tx_packets"), "200\n").unwrap();
        fs::write(end0.join("rx_errors"), "0\n").unwrap();
        fs::write(end0.join("tx_errors"), "0\n").unwrap();
        fs::write(end0.join("rx_dropped"), "0\n").unwrap();
        fs::write(end0.join("tx_dropped"), "0\n").unwrap();

        fs::write(temp_dir.join("sys/class/net/wlp3s0/operstate"), "up\n").unwrap();
        fs::write(wlp3s0.join("rx_bytes"), "500000\n").unwrap();
        fs::write(wlp3s0.join("tx_bytes"), "50000\n").unwrap();
        fs::write(wlp3s0.join("rx_packets"), "500\n").unwrap();
        fs::write(wlp3s0.join("tx_packets"), "50\n").unwrap();
        fs::write(wlp3s0.join("rx_errors"), "0\n").unwrap();
        fs::write(wlp3s0.join("tx_errors"), "0\n").unwrap();
        fs::write(wlp3s0.join("rx_dropped"), "91\n").unwrap();
        fs::write(wlp3s0.join("tx_dropped"), "0\n").unwrap();

        fs::write(
            proc_net.join("wireless"),
            "Inter-| sta-| Quality\n face | tus | link level noise\nwlp3s0: 0000   57.  -53. -256. 0 0 0 0 91 0\n",
        )
        .unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        reset_network_tracker();

        let snap1 = get_network_snapshot();
        let eth1 = snap1.ethernet.expect("end0 should be discovered");
        assert_eq!(eth1.name, "end0");
        assert!(eth1.is_up);
        assert_eq!(eth1.speed_mbps, Some(2500));
        assert_eq!(eth1.rx_bytes, 100000);
        assert_eq!(eth1.tx_bytes, 200000);

        let wlan1 = snap1.wlan.expect("wlp3s0 should be discovered");
        assert_eq!(wlan1.name, "wlp3s0");
        assert!(wlan1.is_up);
        assert_eq!(wlan1.link_quality, Some(57));
        assert_eq!(wlan1.signal_dbm, Some(-53));
        assert_eq!(wlan1.rx_dropped, 91);

        // Advance counters after 50ms and verify live throughput calculation
        std::thread::sleep(Duration::from_millis(50));
        fs::write(end0.join("rx_bytes"), "150000\n").unwrap();
        fs::write(end0.join("tx_bytes"), "225000\n").unwrap();
        let snap2 = get_network_snapshot();
        let eth2 = snap2.ethernet.unwrap();
        assert!(eth2.rx_bytes_per_sec > 0.0);
        assert!(eth2.tx_bytes_per_sec > 0.0);

        drop(_guard);
        let _ = fs::remove_dir_all(&temp_dir);
    }
}
