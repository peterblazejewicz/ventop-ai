// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use edgetop_core::file_cache::read_cached_bytes_with;
use serde::Serialize;
use std::sync::Mutex;
use std::time::Instant;

/// Memory paging, transfer rate, Pressure Stall Information (PSI), and Qualcomm ICC bandwidth
#[derive(Debug, Clone, Serialize, Default)]
pub struct MemoryTransferMetrics {
    pub pgpgin_kb_total: u64,
    pub pgpgout_kb_total: u64,
    pub pgfault_total: u64,
    pub pgmajfault_total: u64,
    pub page_in_bytes_per_sec: f64,
    pub page_out_bytes_per_sec: f64,
    pub page_faults_per_sec: f64,
    pub major_faults_per_sec: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub psi_cpu_some_avg10: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub psi_mem_some_avg10: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub psi_io_some_avg10: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icc_mem_noc_avg_kbps: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icc_mem_noc_peak_kbps: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icc_cpu_l3_peak_kbps: Option<u64>,
}

#[derive(Clone, Copy)]
struct PrevVmStat {
    pgpgin_kb: u64,
    pgpgout_kb: u64,
    pgfault: u64,
    pgmajfault: u64,
    timestamp: Instant,
}

static PREV_VMSTAT: Mutex<Option<PrevVmStat>> = Mutex::new(None);

/// Reset memory transfer tracker (useful for deterministic fixture tests)
pub fn reset_memory_transfer_tracker() {
    let mut guard = PREV_VMSTAT.lock().unwrap_or_else(|e| e.into_inner());
    *guard = None;
}

/// Parse `/proc/vmstat` content for `pgpgin`, `pgpgout`, `pgfault`, `pgmajfault`
pub fn parse_proc_vmstat(content: &str) -> (u64, u64, u64, u64) {
    let mut pgpgin = 0u64;
    let mut pgpgout = 0u64;
    let mut pgfault = 0u64;
    let mut pgmajfault = 0u64;

    for line in content.lines() {
        if let Some(val) = line.strip_prefix("pgpgin ") {
            pgpgin = val.trim().parse().unwrap_or(0);
        } else if let Some(val) = line.strip_prefix("pgpgout ") {
            pgpgout = val.trim().parse().unwrap_or(0);
        } else if let Some(val) = line.strip_prefix("pgfault ") {
            pgfault = val.trim().parse().unwrap_or(0);
        } else if let Some(val) = line.strip_prefix("pgmajfault ") {
            pgmajfault = val.trim().parse().unwrap_or(0);
        }
    }

    (pgpgin, pgpgout, pgfault, pgmajfault)
}

/// Parse `some avg10=X.XX` from `/proc/pressure/{cpu,memory,io}`
pub fn parse_psi_some_avg10(content: &str) -> Option<f32> {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("some ") {
            for token in trimmed.split_whitespace() {
                if let Some(val_str) = token.strip_prefix("avg10=") {
                    if let Ok(v) = val_str.parse::<f32>() {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}

/// Parse `/sys/kernel/debug/interconnect/interconnect_summary` for `qns_mem_noc_hf` and `epss_l3` bandwidths (in KB/s)
pub fn parse_icc_summary(content: &str) -> (Option<u64>, Option<u64>, Option<u64>) {
    let mut mem_noc_avg = None;
    let mut mem_noc_peak = None;
    let mut cpu_l3_peak: Option<u64> = None;

    for line in content.lines() {
        let trimmed = line.trim();
        // Top-level node rows in interconnect_summary do not start with deep indentation of consumer sub-rows
        if line.starts_with("   ") {
            continue;
        }
        let mut iter = trimmed.split_whitespace();
        let Some(node_name) = iter.next() else {
            continue;
        };
        let is_mem_noc = node_name == "qns_mem_noc_hf" || node_name == "ebi";
        let is_epss_l3 = node_name.starts_with("epss_l3");
        if !is_mem_noc && !is_epss_l3 {
            continue;
        }
        let mut riter = trimmed.split_whitespace().rev();
        let (Some(peak_str), Some(avg_str), Some(_tag), Some(_node)) =
            (riter.next(), riter.next(), riter.next(), riter.next())
        else {
            continue;
        };
        if let (Ok(avg_val), Ok(peak_val)) = (avg_str.parse::<u64>(), peak_str.parse::<u64>()) {
            if is_mem_noc {
                mem_noc_avg = Some(avg_val);
                mem_noc_peak = Some(peak_val);
            } else {
                cpu_l3_peak = Some(cpu_l3_peak.map_or(peak_val, |prev| prev.max(peak_val)));
            }
        }
    }

    (mem_noc_avg, mem_noc_peak, cpu_l3_peak)
}

/// Collect memory transfer rates, PSI pressure stalls, and Qualcomm interconnect bandwidth
pub fn get_memory_transfer_metrics() -> MemoryTransferMetrics {
    let (pgpgin_kb, pgpgout_kb, pgfault, pgmajfault) =
        read_cached_bytes_with("/proc/vmstat", |bytes| {
            std::str::from_utf8(bytes)
                .map(parse_proc_vmstat)
                .unwrap_or((0, 0, 0, 0))
        })
        .unwrap_or((0, 0, 0, 0));

    let now = Instant::now();
    let mut page_in_bytes_per_sec = 0.0;
    let mut page_out_bytes_per_sec = 0.0;
    let mut page_faults_per_sec = 0.0;
    let mut major_faults_per_sec = 0.0;

    {
        let mut guard = PREV_VMSTAT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = *guard {
            let elapsed = now.duration_since(prev.timestamp).as_secs_f64();
            if elapsed >= 0.02 {
                let din_bytes = pgpgin_kb
                    .saturating_sub(prev.pgpgin_kb)
                    .saturating_mul(1024);
                let dout_bytes = pgpgout_kb
                    .saturating_sub(prev.pgpgout_kb)
                    .saturating_mul(1024);
                let dfault = pgfault.saturating_sub(prev.pgfault);
                let dmaj = pgmajfault.saturating_sub(prev.pgmajfault);

                page_in_bytes_per_sec = ((din_bytes as f64 / elapsed) * 10.0).round() / 10.0;
                page_out_bytes_per_sec = ((dout_bytes as f64 / elapsed) * 10.0).round() / 10.0;
                page_faults_per_sec = ((dfault as f64 / elapsed) * 10.0).round() / 10.0;
                major_faults_per_sec = ((dmaj as f64 / elapsed) * 10.0).round() / 10.0;
            }
        }
        *guard = Some(PrevVmStat {
            pgpgin_kb,
            pgpgout_kb,
            pgfault,
            pgmajfault,
            timestamp: now,
        });
    }

    let parse_psi_bytes = |b: &[u8]| std::str::from_utf8(b).ok().and_then(parse_psi_some_avg10);
    let psi_cpu_some_avg10 = read_cached_bytes_with("/proc/pressure/cpu", parse_psi_bytes)
        .ok()
        .flatten();
    let psi_mem_some_avg10 = read_cached_bytes_with("/proc/pressure/memory", parse_psi_bytes)
        .ok()
        .flatten();
    let psi_io_some_avg10 = read_cached_bytes_with("/proc/pressure/io", parse_psi_bytes)
        .ok()
        .flatten();

    let (icc_mem_noc_avg_kbps, icc_mem_noc_peak_kbps, icc_cpu_l3_peak_kbps) =
        read_cached_bytes_with(
            "/sys/kernel/debug/interconnect/interconnect_summary",
            |bytes| {
                std::str::from_utf8(bytes)
                    .map(parse_icc_summary)
                    .unwrap_or((None, None, None))
            },
        )
        .unwrap_or((None, None, None));

    MemoryTransferMetrics {
        pgpgin_kb_total: pgpgin_kb,
        pgpgout_kb_total: pgpgout_kb,
        pgfault_total: pgfault,
        pgmajfault_total: pgmajfault,
        page_in_bytes_per_sec,
        page_out_bytes_per_sec,
        page_faults_per_sec,
        major_faults_per_sec,
        psi_cpu_some_avg10,
        psi_mem_some_avg10,
        psi_io_some_avg10,
        icc_mem_noc_avg_kbps,
        icc_mem_noc_peak_kbps,
        icc_cpu_l3_peak_kbps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_proc_vmstat_and_psi() {
        let vm = "nr_free_pages 3000000\npgpgin 2537030\npgpgout 159233\npgfault 2029406\npgmajfault 5402\n";
        let (p_in, p_out, pf, pmf) = parse_proc_vmstat(vm);
        assert_eq!(p_in, 2537030);
        assert_eq!(p_out, 159233);
        assert_eq!(pf, 2029406);
        assert_eq!(pmf, 5402);

        let psi = "some avg10=0.75 avg60=0.64 avg300=0.37 total=9584358\nfull avg10=0.00 avg60=0.03 avg300=0.36 total=7448520\n";
        assert_eq!(parse_psi_some_avg10(psi), Some(0.75));
    }

    #[test]
    fn test_parse_icc_summary() {
        let icc = "\
 node                                  tag          avg         peak
--------------------------------------------------------------------
epss_l3_master                           0            0     29491200
   18321000.cpufreq:cpu0                 0            0     29491200
epss_l3_cl1_master                       0            0     39321600
qns_mem_noc_hf                           0       310293       800000
";
        let (mem_avg, mem_peak, l3_peak) = parse_icc_summary(icc);
        assert_eq!(mem_avg, Some(310293));
        assert_eq!(mem_peak, Some(800000));
        assert_eq!(l3_peak, Some(39321600));
    }
}
