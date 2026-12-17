// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

//! The Arduino Ventuno Q as an [`edgetop_core::EdgePlatform`].
//!
//! edgetop-core runs the CLI modes, the NDJSON stream loop, `--summary`, the MCP servers and the
//! schema table; this module supplies the board: snapshot collection, the summary sample, the
//! AI diagnostics, the schema and the `--oneshot` text.

use std::borrow::Cow;

use edgetop_core::prof;
use edgetop_core::{
    AcceleratorPhase, AiDiagnostics, EdgePlatform, PlatformMetadata, ProcessLifecycleEvent,
    SchemaField, SummarySample, TickContext,
};
use sysinfo::System;

use crate::hardware::{calibrate_idle_baseline, get_idle_baseline_watts, set_idle_baseline_watts};
use crate::snapshot::{
    collect_snapshot, collect_snapshot_continuous, format_oneshot, get_schema_json, VentopSnapshot,
    SCHEMA_FIELDS,
};
use crate::sysinfo_ext::CpuMemSampler;

/// Identity and defaults of ventop-ai.
pub static METADATA: PlatformMetadata = PlatformMetadata {
    binary_name: "ventop-ai",
    board_name: "Arduino Ventuno Q",
    description: "Arduino Ventuno Q Dual-Brain & Hexagon NPU System Monitor",
    version: env!("CARGO_PKG_VERSION"),
    default_idle_baseline_w: 11.3,
    default_stream_interval_ms: 200,
    mcp_server_name: "ventop-ai",
    mcp_scheme: "ventop",
    default_mark_file: "/tmp/ventop.mark",
    accelerator_name: "Hexagon v75 HTP NPU",
};

/// The Ventuno Q board: owns the state that CPU and process rates are measured against.
pub struct VentunoPlatform {
    /// Process list for `--proc` outside the `/proc` fast path (fixture sysfs roots).
    sys: System,
    /// Per-core CPU %, the `/proc/stat` total and memory: one read of each file per snapshot.
    cpu_mem: CpuMemSampler,
    /// `--proc` patterns; used when a tick context brings none (MCP requests).
    tracked_patterns: Vec<String>,
    include_threads: bool,
    /// Measure CPU over a short window before the first snapshot (`--json`, `--oneshot`).
    oneshot_window: bool,
}

impl VentunoPlatform {
    pub fn new(tracked_patterns: Vec<String>, include_threads: bool) -> Self {
        Self {
            sys: System::new(),
            cpu_mem: CpuMemSampler::default(),
            tracked_patterns,
            include_threads,
            oneshot_window: false,
        }
    }

    /// One-shot modes: user/system/idle % are measured over a 250 ms window, not since boot.
    pub fn with_oneshot_window(mut self) -> Self {
        self.oneshot_window = true;
        self
    }
}

impl EdgePlatform for VentunoPlatform {
    type Snapshot = VentopSnapshot;

    fn metadata(&self) -> &PlatformMetadata {
        &METADATA
    }

    fn collect_snapshot(&mut self, ctx: &TickContext) -> VentopSnapshot {
        let patterns = if ctx.tracked_patterns.is_empty() {
            self.tracked_patterns.clone()
        } else {
            ctx.tracked_patterns.clone()
        };
        let include_threads = ctx.include_threads || self.include_threads;

        if self.oneshot_window {
            // Once: CPU % over the window. A one-shot snapshot has no tick interval.
            self.oneshot_window = false;
            let mut snapshot =
                collect_snapshot(&mut self.sys, &mut self.cpu_mem, &patterns, include_threads);
            snapshot.marker = ctx.marker.clone();
            return snapshot;
        }

        prof::time("sysinfo", || self.cpu_mem.refresh());
        if !patterns.is_empty() {
            prof::time("proc.refresh", || {
                crate::sysinfo_ext::refresh_tracked_processes(&mut self.sys, &patterns)
            });
        }
        let mut snapshot =
            collect_snapshot_continuous(&self.sys, &self.cpu_mem, &patterns, include_threads);
        snapshot.interval_ms = ctx.interval_ms;
        snapshot.marker = ctx.marker.clone();
        snapshot
    }

    fn extract_summary_sample(
        &self,
        s: &VentopSnapshot,
        active_threshold_pct: f32,
    ) -> SummarySample {
        let npu = &s.hexagon_npu;
        let mut prompt_tokens_processed = 0u32;
        let mut tokens_decoded = 0u32;
        let mut completed_task_tokens: Option<u32> = None;
        let mut prompt_tps: Option<f32> = None;
        let mut decode_tps: Option<f32> = None;
        for em in npu
            .active_processes
            .iter()
            .filter_map(|p| p.engine_metrics.as_ref())
        {
            prompt_tokens_processed = prompt_tokens_processed.max(em.prompt_tokens_processed);
            tokens_decoded = tokens_decoded.max(em.tokens_decoded);
            if let Some(c) = em.completed_task_tokens {
                completed_task_tokens = Some(completed_task_tokens.unwrap_or(0).max(c));
            }
            if em.prompt_tokens_per_sec > 0.0 {
                prompt_tps = Some(em.prompt_tokens_per_sec);
            }
            if em.decode_tokens_per_sec > 0.0 {
                decode_tps = Some(em.decode_tokens_per_sec);
            }
        }

        let mut temps = Vec::new();
        let t = &s.thermals;
        for (zone, value) in [
            ("CPU Gold", t.cpu_gold_celsius),
            ("CPU Silver", t.cpu_silver_celsius),
            ("GPU Adreno", t.gpu_celsius),
            ("NPU Hexagon", t.npu_nsp_celsius),
            ("RAM LPDDR5", t.ram_celsius),
            ("PMIC / Board", t.pmic_board_celsius),
        ] {
            if let Some(v) = value {
                temps.push((zone.to_string(), v as f32));
            }
        }

        let busiest = s.tracked_processes.as_ref().and_then(|procs| {
            procs
                .iter()
                .min_by(|a, b| crate::sysinfo_ext::busiest_first(a, b))
        });
        let net_rx: f64 = s
            .network
            .interfaces
            .iter()
            .map(|i| i.rx_bytes_per_sec)
            .sum();
        let net_tx: f64 = s
            .network
            .interfaces
            .iter()
            .map(|i| i.tx_bytes_per_sec)
            .sum();
        let accelerator_active =
            !npu.activity_status.starts_with("Idle") && !npu.activity_status.starts_with("Offline");

        // Disk totals over every built-in drive (eMMC + NVMe); util is the busiest drive.
        let (disk_read, disk_write, disk_util) = if s.storage.drives.is_empty() {
            (
                s.storage.read_bytes_per_sec,
                s.storage.write_bytes_per_sec,
                s.storage.util_pct,
            )
        } else {
            s.storage.drives.iter().fold((0.0, 0.0, 0.0f32), |acc, d| {
                (
                    acc.0 + d.read_bytes_per_sec,
                    acc.1 + d.write_bytes_per_sec,
                    acc.2.max(d.util_pct),
                )
            })
        };

        SummarySample {
            interval_secs: s.interval_ms.unwrap_or(200.0) / 1000.0,
            power_w: s.power_fan.board_power_watts,
            fan_rpm: s.power_fan.fan_rpm,
            cpu_total_pct: s.cpu.total_load_pct,
            cpu_big_pct: s.cpu.big_cluster_load_pct,
            cpu_little_pct: s.cpu.little_cluster_load_pct,
            gpu_duty_pct: s.gpu.duty_cycle_pct,
            ram_available_gb: s.memory.available_bytes as f64 / 1_073_741_824.0,
            disk_read_mb_s: disk_read / 1_048_576.0,
            disk_write_mb_s: disk_write / 1_048_576.0,
            disk_util_pct: disk_util,
            net_rx_mb_s: net_rx / 1_048_576.0,
            net_tx_mb_s: net_tx / 1_048_576.0,
            temps,
            thermal_status: None,
            accelerator_active,
            accelerator_phase: AcceleratorPhase::from_activity_status(npu.activity_status),
            is_heuristic: npu.activity_source != "engine_slots",
            prompt_tokens_processed,
            tokens_decoded,
            completed_task_tokens,
            prompt_tps,
            decode_tps,
            tracked_proc_busy: s
                .tracked_processes
                .as_ref()
                .is_some_and(|procs| procs.iter().any(|p| p.cpu_pct >= active_threshold_pct)),
            marker: s.marker.clone(),
            tracked_proc_name: busiest.map(|p| p.name.clone()),
            tracked_proc_cpu_pct: busiest.map(|p| p.cpu_pct),
            tracked_proc_big_cpu_pct: busiest.map(|p| p.big_cores_cpu_pct),
            tracked_proc_little_cpu_pct: busiest.map(|p| p.little_cores_cpu_pct),
            tracked_proc_big_threads: busiest.map(|p| p.big_cores_count as u32),
            tracked_proc_little_threads: busiest.map(|p| p.little_cores_count as u32),
            tracked_proc_rss_mb: busiest.map(|p| p.rss_mb),
            tracked_proc_eco_qos: None,
        }
    }

    fn extract_diagnostics(&self, s: &VentopSnapshot) -> AiDiagnostics {
        let d = &s.ai_diagnostics;
        AiDiagnostics {
            health_status: d.health_status.clone(),
            active_bottlenecks: d.active_bottlenecks.clone(),
            npu_status: d.npu_status.clone(),
            thermal_headroom_c: d.thermal_headroom_c,
            thermal_status: None,
            power_efficiency: d.power_efficiency.clone(),
            summary: d.summary.clone(),
            recommendations: d.recommendations.clone(),
        }
    }

    /// Diagnostics plus the headline figures an agent asks for next (as in ventop-ai 0.4).
    fn mcp_diagnostics_payload(&self, s: &VentopSnapshot) -> serde_json::Value {
        let ram_pct = if s.memory.total_bytes > 0 {
            (s.memory.used_bytes as f64 / s.memory.total_bytes as f64) * 100.0
        } else {
            0.0
        };
        serde_json::json!({
            "timestamp_unix_ms": s.timestamp_unix_ms,
            "board": s.host.board,
            "soc": s.host.soc,
            "ai_diagnostics": s.ai_diagnostics,
            "headline_metrics": {
                "cpu_total_load_pct": s.cpu.total_load_pct,
                "cpu_iowait_pct": s.cpu.iowait_pct,
                "npu_state": s.hexagon_npu.remoteproc_state,
                "npu_activity_status": s.hexagon_npu.activity_status,
                "npu_vram_mb": s.hexagon_npu.vram_allocated_mb,
                "npu_glink_irq_s": s.hexagon_npu.glink_interrupts_per_sec,
                "gpu_freq_mhz": s.gpu.cur_freq_mhz,
                "gpu_duty_cycle_pct": s.gpu.duty_cycle_pct,
                "gpu_vram_mb": s.gpu.vram_used_mb,
                "ram_usage_pct": (ram_pct * 10.0).round() / 10.0,
                "disk_util_pct": s.storage.util_pct,
                "disk_used_pct": s.storage.root_used_pct,
                "board_power_watts": s.power_fan.board_power_watts,
                "fan_rpm": s.power_fan.fan_rpm,
                "drives": s.storage.drives.iter().map(|d| {
                    let main = d.mounts.first();
                    serde_json::json!({
                        "device": d.device,
                        "kind": d.kind,
                        "mount": main.map(|m| m.mount_point.as_str()),
                        "used_pct": main.map(|m| m.used_pct),
                        "util_pct": d.util_pct,
                        "temp_c": d.temp_c,
                        "pcie_link_degraded": d.pcie_link.as_ref().map(|l| l.degraded),
                    })
                }).collect::<Vec<_>>()
            }
        })
    }

    /// The 48 raw thermal zones stay out unless the agent asks for them (as in ventop-ai 0.4).
    fn mcp_snapshot_payload(
        &self,
        s: &VentopSnapshot,
        include_raw_thermals: Option<bool>,
    ) -> serde_json::Value {
        // Through text, not `to_value`: a `Value` widens f32 to f64 and prints 63.8 as
        // 63.79999923706055 (about 100 extra bytes per snapshot).
        let text = self.mcp_snapshot_json(s, include_raw_thermals);
        serde_json::from_str(&text).unwrap_or_default()
    }

    fn mcp_snapshot_json(&self, s: &VentopSnapshot, include_raw_thermals: Option<bool>) -> String {
        if include_raw_thermals == Some(true) {
            serde_json::to_string(s).unwrap_or_default()
        } else {
            crate::hardware::thermals::with_omitted_raw_thermals(|| {
                serde_json::to_string(s).unwrap_or_default()
            })
        }
    }

    fn schema_json(&self) -> &'static str {
        get_schema_json()
    }

    fn schema_fields(&self) -> &'static [SchemaField] {
        SCHEMA_FIELDS
    }

    fn format_oneshot(&self, s: &VentopSnapshot) -> String {
        format_oneshot(s)
    }

    fn current_tracked_processes(&self, s: &VentopSnapshot) -> Vec<(u32, String)> {
        s.tracked_processes
            .as_ref()
            .map(|procs| procs.iter().map(|p| (p.pid, p.name.clone())).collect())
            .unwrap_or_default()
    }

    fn attach_events(&self, s: &mut VentopSnapshot, events: Vec<ProcessLifecycleEvent>) {
        s.events = events
            .into_iter()
            .map(|e| crate::snapshot::ProcessLifecycleEvent {
                event: match e.event {
                    Cow::Borrowed(name) => name,
                    Cow::Owned(name) if name == "started" => "started",
                    Cow::Owned(name) if name == "exited" => "exited",
                    Cow::Owned(_) => "changed",
                },
                pid: e.pid,
                name: e.name,
                timestamp_unix_ms: e.timestamp_unix_ms,
            })
            .collect();
    }

    fn calibrate_idle_baseline(&mut self) {
        match calibrate_idle_baseline(3, std::time::Duration::from_millis(200)) {
            Some(w) => eprintln!("[ventop-ai] Calibrated idle power baseline: {:.2} W", w),
            None => eprintln!(
                "[ventop-ai] Hardware power monitor unavailable; using default baseline ({:.1} W)",
                get_idle_baseline_watts()
            ),
        }
    }

    fn set_idle_baseline_w(&mut self, w: f64) {
        set_idle_baseline_watts(w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use edgetop_core::mcp::handle_mcp_request;
    use serde_json::json;

    fn call(
        platform: &mut VentunoPlatform,
        method: &str,
        params: serde_json::Value,
    ) -> serde_json::Value {
        let req = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        handle_mcp_request(platform, &req, None).expect("a request with an id gets a response")
    }

    #[test]
    fn test_mcp_initialize_and_tools_list() {
        let mut platform = VentunoPlatform::new(Vec::new(), false);
        let init = call(&mut platform, "initialize", json!({}));
        assert_eq!(init["result"]["serverInfo"]["name"], "ventop-ai");

        let tools = call(&mut platform, "tools/list", json!({}));
        let names: Vec<&str> = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        for tool in [
            "get_ai_diagnostics",
            "get_telemetry_snapshot",
            "get_hardware_schema",
            "inject_stream_marker",
        ] {
            assert!(names.contains(&tool), "{tool} missing from {names:?}");
        }

        let resources = call(&mut platform, "resources/list", json!({}));
        let uris = resources["result"]["resources"].to_string();
        assert!(uris.contains("ventop://telemetry/snapshot"), "{uris}");
    }

    #[test]
    fn test_mcp_tool_texts_are_board_json() {
        let mut platform = VentunoPlatform::new(Vec::new(), false);
        let diag = call(
            &mut platform,
            "tools/call",
            json!({"name": "get_ai_diagnostics", "arguments": {}}),
        );
        let text = diag["result"]["content"][0]["text"].as_str().unwrap();
        let v: serde_json::Value = serde_json::from_str(text).unwrap();
        assert!(v["ai_diagnostics"]["health_status"].is_string(), "{v}");
        assert!(
            v["headline_metrics"].get("npu_glink_irq_s").is_some(),
            "{v}"
        );

        let snap = call(
            &mut platform,
            "tools/call",
            json!({"name": "get_telemetry_snapshot", "arguments": {}}),
        );
        let text = snap["result"]["content"][0]["text"].as_str().unwrap();
        let v: serde_json::Value = serde_json::from_str(text).unwrap();
        assert!(v["hexagon_npu"].is_object() && v["ai_diagnostics"].is_object());
        assert_eq!(
            v["thermals"]["raw_zones"],
            json!({}),
            "raw zones only on request"
        );
        assert!(
            !text.contains("9999999"),
            "f32 fields keep their short form: {text}"
        );
    }

    #[test]
    fn test_mcp_snapshot_json_matches_payload() {
        let platform = VentunoPlatform::new(Vec::new(), false);
        let sys = System::new();
        let mut snap = collect_snapshot_continuous(
            &sys,
            &crate::sysinfo_ext::CpuMemSampler::default(),
            &[],
            false,
        );
        snap.thermals.raw_zones.insert("cpu-0-0".to_string(), 42);
        snap.cpu.total_load_pct = 63.8;
        snap.interval_ms = Some(200.0);
        snap.marker = Some("decode_start".to_string());

        let json_default = platform.mcp_snapshot_json(&snap, None);
        let val_default: serde_json::Value = serde_json::from_str(&json_default).unwrap();
        assert_eq!(val_default["thermals"]["raw_zones"], json!({}));
        assert!(
            json_default.contains("63.8"),
            "short f32 preserved: {json_default}"
        );
        assert!(!json_default.contains("63.799999"));

        let json_raw = platform.mcp_snapshot_json(&snap, Some(true));
        let val_raw: serde_json::Value = serde_json::from_str(&json_raw).unwrap();
        assert_eq!(val_raw["thermals"]["raw_zones"]["cpu-0-0"], json!(42));

        let mut expected_default = serde_json::from_str::<serde_json::Value>(&json_raw).unwrap();
        expected_default["thermals"]["raw_zones"] = json!({});
        assert_eq!(val_default, expected_default);
    }

    #[test]
    fn test_events_keep_their_names() {
        let platform = VentunoPlatform::new(Vec::new(), false);
        let sys = System::new();
        let mut snap = collect_snapshot_continuous(
            &sys,
            &crate::sysinfo_ext::CpuMemSampler::default(),
            &[],
            false,
        );
        let ev = |event: Cow<'static, str>| ProcessLifecycleEvent {
            event,
            pid: 7,
            name: "llama-server".into(),
            timestamp_unix_ms: 1,
        };
        platform.attach_events(
            &mut snap,
            vec![
                ev(Cow::Borrowed("started")),
                ev(Cow::Owned("exited".into())),
            ],
        );
        let names: Vec<&str> = snap.events.iter().map(|e| e.event).collect();
        assert_eq!(names, ["started", "exited"]);
    }
}
