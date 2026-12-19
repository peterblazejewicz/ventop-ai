// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use crate::file_cache::{is_default_sysfs_root, read_cached_bytes_with};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// State for tracking GLINK interrupt delta rate
struct GlinkRateTracker {
    last_count: u64,
    last_time: Instant,
}

static GLINK_TRACKER: Mutex<Option<GlinkRateTracker>> = Mutex::new(None);

fn contains_ascii_icase(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

fn is_cdsp_glink_line(line: &str) -> bool {
    contains_ascii_icase(line, "glink")
        && (contains_ascii_icase(line, "cdsp")
            || contains_ascii_icase(line, "compute")
            || line.contains("393216"))
}

/// Extract the numeric Linux IRQ number from a matching CDSP GLINK line in `/proc/interrupts`.
pub fn parse_glink_irq_number_from_str(content: &str) -> Option<u32> {
    for line in content.lines() {
        if is_cdsp_glink_line(line) {
            let first = line.split_whitespace().next()?;
            return first.trim_end_matches(':').parse::<u32>().ok();
        }
    }
    None
}

/// Sum comma-separated per-CPU interrupt counts from `/sys/kernel/irq/<N>/per_cpu_count`.
pub fn parse_per_cpu_count_bytes(bytes: &[u8]) -> Option<u64> {
    let s = std::str::from_utf8(bytes).ok()?.trim();
    if s.is_empty() {
        return None;
    }
    let mut total = 0u64;
    let mut saw_digit = false;
    for part in s.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let val = p.parse::<u64>().ok()?;
        total += val;
        saw_digit = true;
    }
    saw_digit.then_some(total)
}

/// Parse total GLINK mailbox interrupt count specifically associated with CDSP from /proc/interrupts
pub fn read_glink_interrupt_count() -> Option<u64> {
    if is_default_sysfs_root() {
        static CDSP_IRQ_PATH: OnceLock<Option<String>> = OnceLock::new();
        let cached_path = CDSP_IRQ_PATH.get_or_init(|| {
            let irq = read_cached_bytes_with("/proc/interrupts", |b| {
                std::str::from_utf8(b)
                    .ok()
                    .and_then(parse_glink_irq_number_from_str)
            })
            .ok()
            .flatten()?;
            let path = format!("/sys/kernel/irq/{}/per_cpu_count", irq);
            read_cached_bytes_with(&path, parse_per_cpu_count_bytes)
                .ok()
                .flatten()
                .map(|_| path)
        });
        if let Some(path) = cached_path {
            if let Ok(Some(count)) = read_cached_bytes_with(path, parse_per_cpu_count_bytes) {
                return Some(count);
            }
        }
    }

    read_cached_bytes_with("/proc/interrupts", |bytes| {
        std::str::from_utf8(bytes)
            .ok()
            .and_then(parse_glink_interrupt_count_from_str)
    })
    .ok()
    .flatten()
}

/// Parse total GLINK mailbox interrupt count specifically associated with CDSP
pub fn parse_glink_interrupt_count_from_str(content: &str) -> Option<u64> {
    for line in content.lines() {
        // Match explicit cdsp/compute glink labels or Qualcomm IPCC_CLIENT_CDSP (6 << 16 = 393216)
        if is_cdsp_glink_line(line) {
            let mut total = 0u64;
            for part in line.split_whitespace().skip(1) {
                if let Ok(count) = part.parse::<u64>() {
                    total += count;
                } else {
                    break;
                }
            }
            return Some(total);
        }
    }
    None
}

/// Compute delta GLINK mailbox interrupts per second
pub fn get_glink_interrupt_rate() -> u64 {
    let now = Instant::now();
    let current_count = read_glink_interrupt_count().unwrap_or(0);

    let mut tracker_lock = GLINK_TRACKER.lock().unwrap_or_else(|e| e.into_inner());

    if let Some(ref mut tracker) = *tracker_lock {
        let elapsed = now.duration_since(tracker.last_time).as_secs_f64();
        let delta = current_count.saturating_sub(tracker.last_count);

        tracker.last_count = current_count;
        tracker.last_time = now;

        if elapsed > 0.05 {
            return (delta as f64 / elapsed).round() as u64;
        }
        0
    } else {
        *tracker_lock = Some(GlinkRateTracker {
            last_count: current_count,
            last_time: now,
        });
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_glink_rate_survives_a_poisoned_tracker() {
        crate::test_support::poison_mutex(&GLINK_TRACKER);
        // Before the fix, the second panic (the poisoned lock) ended the collection.
        let _ = get_glink_interrupt_rate();
        let _ = get_glink_interrupt_rate();
    }

    #[test]
    fn test_glink_interrupt_parsing_filters_adsp() {
        let content = "\
 12:       1000       2000       GICv3  12  glink-smem-adsp\n\
 24:        150        350       GICv3  24  glink-smem-cdsp\n";
        let count = parse_glink_interrupt_count_from_str(content).expect("should find CDSP line");
        assert_eq!(count, 500); // 150 + 350, correctly ignoring 3000 from ADSP!

        let adsp_only = " 12: 1000 2000 GICv3 12 glink-smem-adsp\n";
        assert_eq!(parse_glink_interrupt_count_from_str(adsp_only), None);
    }

    #[test]
    fn test_glink_irq_number_and_per_cpu_count_parsing() {
        let proc_irq = "\
303:        452          0          0          0          0          0          1          0      ipcc 196608 Edge      glink-smem\n\
300:         75          0          0          0          0          0          0          0      ipcc 393216 Edge      glink-smem\n";
        assert_eq!(parse_glink_irq_number_from_str(proc_irq), Some(300));
        assert_eq!(parse_glink_interrupt_count_from_str(proc_irq), Some(75));
        assert_eq!(parse_per_cpu_count_bytes(b"75,0,0,0,0,0,0,0\n"), Some(75));
        assert_eq!(parse_per_cpu_count_bytes(b"10,20,30,40\n"), Some(100));
        assert_eq!(parse_per_cpu_count_bytes(b""), None);
    }
}
