// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

//! AI-Focused Diagnostic Abstraction Layer and Headless Model Context Protocol (MCP) Server.
//!
//! Provides:
//! 1. [`AiDiagnostics`]: A synthesized, token-efficient diagnostic abstraction layer on top of raw
//!    hardware counters, detecting bottlenecks across CPU, Hexagon v75 NPU, Adreno 623 GPU,
//!    LPDDR5 Memory/PSI, eMMC Storage, Ethernet/Wi-Fi Network, Thermals, and STM32H5 Action Brain.
//! 2. Zero-dependency synchronous MCP server supporting:
//!    - `stdio` transport (`ventop-ai --mcp`)
//!    - Network HTTP JSON-RPC + SSE streaming (`ventop-ai --mcp-listen 0.0.0.0:8765` or `--mcp-port 8765`)

use crate::action_brain::ActionBrainSnapshot;
use crate::hardware::{
    AdrenoGpuMetrics, HardwarePowerFan, NetworkSnapshot, StorageSnapshot, VentunoThermals,
};
use crate::hexagon::HexagonNpuSnapshot;
use crate::snapshot::{
    collect_snapshot_continuous, get_schema_json, CpuSnapshot, MemorySnapshot, StreamOptions,
    VentopSnapshot,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use sysinfo::System;

const THERMAL_THROTTLE_LIMIT_C: i32 = 85;

/// High-level AI-focused diagnostic synthesis computed from board telemetry.
#[derive(Debug, Clone, Serialize, Default)]
pub struct AiDiagnostics {
    /// Overall board health classification: "nominal", "elevated", "warning", or "critical"
    pub health_status: String,
    /// Active subsystem bottleneck identifiers
    pub active_bottlenecks: Vec<String>,
    /// Hexagon v75 HTP NPU operational state: "active_inference", "model_loaded_idle", "throttled", "idle_online", or "offline"
    pub npu_status: String,
    /// Minimum thermal margin (in °C) below the 85°C silicon throttle threshold
    pub thermal_headroom_c: Option<i32>,
    /// Power efficiency metric (e.g. tok/s/W during LLM generation, or net power delta)
    pub power_efficiency: Option<String>,
    /// Single-sentence diagnostic summary suitable for LLM reasoning context
    pub summary: String,
    /// Actionable tuning or remediation recommendations
    pub recommendations: Vec<String>,
}

/// Synthesize [`AiDiagnostics`] from subsystem telemetry snapshots.
#[allow(clippy::too_many_arguments)]
pub fn compute_ai_diagnostics(
    cpu: &CpuSnapshot,
    memory: &MemorySnapshot,
    gpu: &AdrenoGpuMetrics,
    hexagon_npu: &HexagonNpuSnapshot,
    action_brain: &ActionBrainSnapshot,
    thermals: &VentunoThermals,
    power_fan: &HardwarePowerFan,
    storage: &StorageSnapshot,
    network: &NetworkSnapshot,
) -> AiDiagnostics {
    let mut bottlenecks = Vec::new();
    let mut recommendations = Vec::new();
    let mut severity = 0u8; // 0 = nominal, 1 = elevated, 2 = warning, 3 = critical

    // 1. CPU & I/O Wait assessment
    if cpu.total_load_pct >= 90.0 {
        bottlenecks.push("cpu_saturation".to_string());
        severity = severity.max(2);
        recommendations.push(
            "CPU utilization >=90%; offload matrix/LLM layers to Hexagon HTP0 (-dev HTP0 -ngl 99) or Adreno GPU."
                .to_string(),
        );
    } else if cpu.total_load_pct >= 75.0 {
        severity = severity.max(1);
    }

    if cpu.iowait_pct >= 20.0 {
        bottlenecks.push("cpu_iowait_stall".to_string());
        severity = severity.max(2);
        recommendations.push(
            "High CPU iowait (>=20%); inspect eMMC writeback or mmap model loading stalls."
                .to_string(),
        );
    }

    // 2. Hexagon NPU assessment
    let npu_throttled = hexagon_npu.throttle_level.unwrap_or(0) > 0;
    let npu_has_procs = !hexagon_npu.active_processes.is_empty();
    let npu_active_infer = !hexagon_npu.activity_status.starts_with("Idle")
        && !hexagon_npu.activity_status.starts_with("Offline");

    let npu_status = if !hexagon_npu.remoteproc_state.eq_ignore_ascii_case("running")
        && !hexagon_npu
            .remoteproc_state
            .eq_ignore_ascii_case("attached")
    {
        "offline".to_string()
    } else if npu_throttled {
        bottlenecks.push("npu_thermal_throttling".to_string());
        severity = severity.max(3);
        recommendations.push(
            "Hexagon CDSP thermal cooling state > 0; verify EMC2305 PWM fan RPM and heatsink airflow."
                .to_string(),
        );
        "throttled".to_string()
    } else if npu_active_infer {
        "active_inference".to_string()
    } else if npu_has_procs || hexagon_npu.vram_allocated_mb.unwrap_or(0) > 0 {
        "model_loaded_idle".to_string()
    } else {
        "idle_online".to_string()
    };

    // Check if NPU process has excessive little-core thread placement during inference
    for proc in &hexagon_npu.active_processes {
        if proc.little_cores_cpu_pct > proc.big_cores_cpu_pct && proc.polling_cpu_pct > 25.0 {
            bottlenecks.push("npu_host_thread_on_silver_cores".to_string());
            severity = severity.max(1);
            recommendations.push(format!(
                "Process {} (PID {}) is scheduling host polling threads on Silver A55 cores; pin to Gold/Prime cores 0-3 (taskset -c 0-3).",
                proc.name, proc.pid
            ));
        }
    }

    // 3. Adreno 623 GPU assessment
    if let Some(gpu_busy) = gpu.duty_cycle_pct {
        if gpu_busy >= 90.0 {
            bottlenecks.push("gpu_saturation".to_string());
            severity = severity.max(2);
        } else if gpu_busy >= 70.0 {
            severity = severity.max(1);
        }
    }

    // 4. Memory, Swap & PSI assessment
    let ram_usage_pct = if memory.total_bytes > 0 {
        (memory.used_bytes as f64 / memory.total_bytes as f64) * 100.0
    } else {
        0.0
    };
    if ram_usage_pct >= 90.0 {
        bottlenecks.push("memory_pressure_critical".to_string());
        severity = severity.max(3);
        recommendations.push(
            "Unified LPDDR5 RAM usage >=90%; risk of OOM or FastRPC DMA-BUF allocation failure."
                .to_string(),
        );
    } else if ram_usage_pct >= 80.0 {
        bottlenecks.push("memory_pressure_elevated".to_string());
        severity = severity.max(1);
    }

    if let Some(ref transfers) = memory.transfers {
        if let Some(psi_mem) = transfers.psi_mem_some_avg10 {
            if psi_mem >= 10.0 {
                bottlenecks.push("memory_psi_stall".to_string());
                severity = severity.max(2);
            }
        }
        if transfers.major_faults_per_sec >= 50.0 {
            bottlenecks.push("major_page_fault_thrashing".to_string());
            severity = severity.max(2);
        }
    }

    // 5. Storage Capacity & I/O assessment
    let avail_mb = storage.root_available_bytes / 1_048_576;
    if storage.root_used_pct >= 95.0 {
        bottlenecks.push("storage_capacity_critical".to_string());
        severity = severity.max(3);
        recommendations.push(format!(
            "Root filesystem on {} is {:.1}% full ({} MB available); prune old logs/models immediately.",
            storage.primary_device, storage.root_used_pct, avail_mb
        ));
    } else if storage.root_used_pct >= 85.0 {
        bottlenecks.push("storage_capacity_high".to_string());
        severity = severity.max(1);
        recommendations.push(format!(
            "Root filesystem on {} is {:.1}% full ({} MB free).",
            storage.primary_device, storage.root_used_pct, avail_mb
        ));
    }
    if storage.util_pct >= 85.0 {
        bottlenecks.push("storage_io_saturation".to_string());
        severity = severity.max(2);
    }

    // 6. Network assessment
    for iface in &network.interfaces {
        if iface.rx_errors > 0 || iface.tx_errors > 0 {
            bottlenecks.push(format!("network_errors_{}", iface.name));
            severity = severity.max(1);
        }
        if let Some(rssi) = iface.signal_dbm {
            if iface.is_up && rssi < -80 {
                bottlenecks.push(format!("wifi_weak_signal_{}", iface.name));
                severity = severity.max(1);
                recommendations.push(format!(
                    "WLAN {} signal is weak ({} dBm); prefer 2.5GbE end0 for low-latency MCP/LLM streaming.",
                    iface.name, rssi
                ));
            }
        }
    }

    // 7. Thermals & Headroom assessment
    let peak_temp = [
        thermals.cpu_gold_celsius,
        thermals.cpu_silver_celsius,
        thermals.gpu_celsius,
        thermals.npu_nsp_celsius,
        thermals.ram_celsius,
        thermals.pmic_board_celsius,
        hexagon_npu.silicon_thermals.peak_celsius,
    ]
    .into_iter()
    .flatten()
    .max();

    let thermal_headroom_c = peak_temp.map(|t| THERMAL_THROTTLE_LIMIT_C - t);
    if let Some(peak) = peak_temp {
        if peak >= THERMAL_THROTTLE_LIMIT_C {
            bottlenecks.push("silicon_thermal_limit_reached".to_string());
            severity = severity.max(3);
        } else if peak >= 75 {
            bottlenecks.push("silicon_temperature_high".to_string());
            severity = severity.max(2);
        }
    }

    // 8. Action Brain assessment
    if !action_brain.router_socket_active || action_brain.serial_device == "Not Connected" {
        bottlenecks.push("action_brain_link_inactive".to_string());
        severity = severity.max(1);
    }

    // 9. Power efficiency calculation
    let total_gen_tps: f64 = hexagon_npu
        .active_processes
        .iter()
        .filter_map(|p| p.engine_metrics.as_ref())
        .map(|m| m.decode_tokens_per_sec as f64)
        .sum();

    let power_efficiency = match (power_fan.board_power_watts, total_gen_tps > 0.0) {
        (Some(watts), true) if watts > 0.1 => Some(format!(
            "{:.2} tok/s/W ({:.1} tok/s @ {:.1}W)",
            total_gen_tps / watts,
            total_gen_tps,
            watts
        )),
        (Some(watts), _) => Some(format!(
            "{:.2}W total ({:+.2}W net above idle)",
            watts, power_fan.power_above_idle_watts
        )),
        _ => None,
    };

    let health_status = match severity {
        0 => "nominal",
        1 => "elevated",
        2 => "warning",
        _ => "critical",
    }
    .to_string();

    let summary = format!(
        "Health={}: CPU {:.1}% (iowait {:.1}%), NPU={} (VRAM {}MB, GLINK {}/s), GPU {}MHz ({:.0}% busy), RAM {:.1}% ({:.1}/{:.1}GB), Disk util {:.0}%, Power {}, Peak Temp {}°C.",
        health_status.to_uppercase(),
        cpu.total_load_pct,
        cpu.iowait_pct,
        npu_status,
        hexagon_npu.vram_allocated_mb.unwrap_or(0),
        hexagon_npu.glink_interrupts_per_sec.unwrap_or(0),
        gpu.cur_freq_mhz.unwrap_or(0),
        gpu.duty_cycle_pct.unwrap_or(0.0),
        ram_usage_pct,
        memory.used_bytes as f64 / 1_073_741_824.0,
        memory.total_bytes as f64 / 1_073_741_824.0,
        storage.util_pct,
        power_fan
            .board_power_watts
            .map(|w| format!("{:.1}W", w))
            .unwrap_or_else(|| "N/A".to_string()),
        peak_temp
            .map(|t| t.to_string())
            .unwrap_or_else(|| "N/A".to_string()),
    );

    AiDiagnostics {
        health_status,
        active_bottlenecks: bottlenecks,
        npu_status,
        thermal_headroom_c,
        power_efficiency,
        summary,
        recommendations,
    }
}

fn sample_snapshot_for_mcp(sys: &mut System, opts: &StreamOptions) -> VentopSnapshot {
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    if !opts.tracked_patterns.is_empty() {
        crate::sysinfo_ext::refresh_tracked_processes(sys, &opts.tracked_patterns);
    }
    collect_snapshot_continuous(sys, &opts.tracked_patterns, opts.include_threads)
}

/// Handle a single MCP JSON-RPC 2.0 request object and return an optional JSON-RPC response.
/// Notifications (requests without an `id`) return `None`.
pub fn handle_mcp_request(req: &Value, sys: &mut System, opts: &StreamOptions) -> Option<Value> {
    // JSON-RPC notifications have no "id" and expect no response
    let id = req.get("id")?.clone();
    let method = req
        .get("method")
        .and_then(|m| m.as_str())
        .unwrap_or_default();

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "subscribe": false, "listChanged": false }
                },
                "serverInfo": {
                    "name": "ventop-ai",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })),
        "ping" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
                    {
                        "name": "get_ai_diagnostics",
                        "description": "Get synthesized AI-focused board health diagnostics, active bottlenecks, NPU inference status, thermal headroom, and tuning recommendations for Arduino Ventuno Q.",
                        "inputSchema": {
                            "type": "object",
                            "properties": {},
                            "required": []
                        }
                    },
                    {
                        "name": "get_telemetry_snapshot",
                        "description": "Capture a complete 1:1 hardware telemetry snapshot across CPU clusters, Hexagon v75 NPU, Adreno 623 GPU, LPDDR5 RAM/PSI/Interconnect, eMMC Storage, Ethernet/Wi-Fi Network, STM32H5 Action Brain, Power/Fan, and Thermals.",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "include_raw_thermals": {
                                    "type": "boolean",
                                    "description": "Whether to retain all 48 raw TSENS zones in the response (default false for token efficiency)."
                                }
                            },
                            "required": []
                        }
                    },
                    {
                        "name": "get_hardware_schema",
                        "description": "Return the self-describing JSON schema and hardware unit dictionary for ventop-ai.",
                        "inputSchema": {
                            "type": "object",
                            "properties": {},
                            "required": []
                        }
                    },
                    {
                        "name": "inject_stream_marker",
                        "description": "Write a phase/task marker into the marker file (/tmp/ventop.mark or --mark-file) to bracket benchmark intervals.",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "marker": {
                                    "type": "string",
                                    "description": "Marker label (e.g. 'prefill_start', 'decode_phase', 'stress_end')."
                                }
                            },
                            "required": ["marker"]
                        }
                    }
                ]
            }
        })),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
            let tool_name = params
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or_default();
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));

            match tool_name {
                "get_ai_diagnostics" => {
                    let snap = sample_snapshot_for_mcp(sys, opts);
                    let ram_pct = if snap.memory.total_bytes > 0 {
                        (snap.memory.used_bytes as f64 / snap.memory.total_bytes as f64) * 100.0
                    } else {
                        0.0
                    };
                    let diag = json!({
                        "timestamp_unix_ms": snap.timestamp_unix_ms,
                        "board": snap.host.board,
                        "soc": snap.host.soc,
                        "ai_diagnostics": snap.ai_diagnostics,
                        "headline_metrics": {
                            "cpu_total_load_pct": snap.cpu.total_load_pct,
                            "cpu_iowait_pct": snap.cpu.iowait_pct,
                            "npu_state": snap.hexagon_npu.remoteproc_state,
                            "npu_activity_status": snap.hexagon_npu.activity_status,
                            "npu_vram_mb": snap.hexagon_npu.vram_allocated_mb,
                            "npu_glink_irq_s": snap.hexagon_npu.glink_interrupts_per_sec,
                            "gpu_freq_mhz": snap.gpu.cur_freq_mhz,
                            "gpu_duty_cycle_pct": snap.gpu.duty_cycle_pct,
                            "gpu_vram_mb": snap.gpu.vram_used_mb,
                            "ram_usage_pct": (ram_pct * 10.0).round() / 10.0,
                            "disk_util_pct": snap.storage.util_pct,
                            "disk_used_pct": snap.storage.root_used_pct,
                            "board_power_watts": snap.power_fan.board_power_watts,
                            "fan_rpm": snap.power_fan.fan_rpm
                        }
                    });
                    let text = serde_json::to_string(&diag).unwrap_or_default();
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        }
                    }))
                }
                "get_telemetry_snapshot" => {
                    let include_raw = args
                        .get("include_raw_thermals")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let mut snap = sample_snapshot_for_mcp(sys, opts);
                    if !include_raw {
                        snap.thermals.raw_zones.clear();
                    }
                    let text = serde_json::to_string(&snap).unwrap_or_default();
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        }
                    }))
                }
                "get_hardware_schema" => {
                    let schema = get_schema_json();
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": schema }],
                            "isError": false
                        }
                    }))
                }
                "inject_stream_marker" => {
                    let marker = args
                        .get("marker")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    let mark_path = opts.mark_file.as_deref().unwrap_or("/tmp/ventop.mark");
                    let resolved = crate::file_cache::resolve_sysfs_path(mark_path);
                    match std::fs::write(&resolved, format!("{}\n", marker)) {
                        Ok(_) => Some(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [{
                                    "type": "text",
                                    "text": format!("Marker '{}' written to {}", marker, resolved.display())
                                }],
                                "isError": false
                            }
                        })),
                        Err(e) => Some(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [{
                                    "type": "text",
                                    "text": format!("Failed to write marker: {}", e)
                                }],
                                "isError": true
                            }
                        })),
                    }
                }
                other => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {
                        "code": -32601,
                        "message": format!("Unknown tool: {}", other)
                    }
                })),
            }
        }
        "resources/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "resources": [
                    {
                        "uri": "ventop://diagnostics/live",
                        "name": "Ventuno Q Live AI Diagnostics",
                        "mimeType": "application/json",
                        "description": "High-level AI diagnostic status, bottleneck flags, and tuning recommendations."
                    },
                    {
                        "uri": "ventop://telemetry/snapshot",
                        "name": "Ventuno Q Full Hardware Telemetry Snapshot",
                        "mimeType": "application/json",
                        "description": "Complete hardware telemetry snapshot across all 11 board surfaces."
                    },
                    {
                        "uri": "ventop://telemetry/schema",
                        "name": "Ventuno Q Telemetry Schema Dictionary",
                        "mimeType": "application/json",
                        "description": "Self-describing field definitions and units."
                    }
                ]
            }
        })),
        "resources/read" => {
            let uri = req
                .get("params")
                .and_then(|p| p.get("uri"))
                .and_then(|u| u.as_str())
                .unwrap_or_default();
            match uri {
                "ventop://diagnostics/live" => {
                    let snap = sample_snapshot_for_mcp(sys, opts);
                    let text = serde_json::to_string(&snap.ai_diagnostics).unwrap_or_default();
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "contents": [{
                                "uri": uri,
                                "mimeType": "application/json",
                                "text": text
                            }]
                        }
                    }))
                }
                "ventop://telemetry/snapshot" => {
                    let mut snap = sample_snapshot_for_mcp(sys, opts);
                    snap.thermals.raw_zones.clear();
                    let text = serde_json::to_string(&snap).unwrap_or_default();
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "contents": [{
                                "uri": uri,
                                "mimeType": "application/json",
                                "text": text
                            }]
                        }
                    }))
                }
                "ventop://telemetry/schema" => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "contents": [{
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": get_schema_json()
                        }]
                    }
                })),
                _ => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {
                        "code": -32602,
                        "message": format!("Unknown resource URI: {}", uri)
                    }
                })),
            }
        }
        _ => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {}", method)
            }
        })),
    }
}

/// Run headless MCP server over `stdio` (newline-delimited JSON-RPC 2.0).
pub fn run_mcp_stdio(opts: &StreamOptions) {
    let mut sys = System::new();
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    let _ = crate::sysinfo_ext::get_cpu_stats();

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();

    for line in stdin.lock().lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(req) => {
                if let Some(resp) = handle_mcp_request(&req, &mut sys, opts) {
                    if let Ok(serialized) = serde_json::to_string(&resp) {
                        let _ = writeln!(stdout, "{}", serialized);
                        let _ = stdout.flush();
                    }
                }
            }
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32700,
                        "message": format!("Parse error: {}", e)
                    }
                });
                if let Ok(serialized) = serde_json::to_string(&err_resp) {
                    let _ = writeln!(stdout, "{}", serialized);
                    let _ = stdout.flush();
                }
            }
        }
    }
}

/// Run headless MCP network server (HTTP JSON-RPC 2.0 + Server-Sent Events `/sse` streaming).
pub fn run_mcp_http_server(bind_addr: &str, opts: &StreamOptions) -> std::io::Result<()> {
    let listener = TcpListener::bind(bind_addr)?;
    eprintln!(
        "[ventop-ai MCP] Listening on http://{} (POST /mcp for JSON-RPC, GET /sse for live telemetry stream)",
        bind_addr
    );

    let mut sys = System::new();
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    let _ = crate::sysinfo_ext::get_cpu_stats();

    for stream in listener.incoming().flatten() {
        let _ = handle_http_connection(stream, &mut sys, opts);
    }
    Ok(())
}

/// Number of live SSE streams of the HTTP MCP server.
static SSE_STREAMS: AtomicUsize = AtomicUsize::new(0);
/// Most SSE streams served at the same time.
const MAX_SSE_STREAMS: usize = 4;

/// Send `notifications/telemetry` events to one SSE client until it disconnects.
fn serve_sse_stream(
    mut stream: TcpStream,
    sys: &mut System,
    opts: &StreamOptions,
) -> std::io::Result<()> {
    let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nAccess-Control-Allow-Origin: *\r\n\r\n";
    stream.write_all(header.as_bytes())?;
    stream.flush()?;

    let interval_ms = opts.interval_ms.max(100);
    loop {
        let mut snap = sample_snapshot_for_mcp(sys, opts);
        snap.interval_ms = Some(interval_ms as f64);
        snap.thermals.raw_zones.clear();
        let event_payload = json!({
            "jsonrpc": "2.0",
            "method": "notifications/telemetry",
            "params": snap
        });
        let data = serde_json::to_string(&event_payload).unwrap_or_default();
        let frame = format!("event: telemetry\ndata: {}\n\n", data);
        if stream.write_all(frame.as_bytes()).is_err() || stream.flush().is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(interval_ms));
    }
    Ok(())
}

fn handle_http_connection(
    mut stream: TcpStream,
    sys: &mut System,
    opts: &StreamOptions,
) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone()?);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }

    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return Ok(());
    }
    let method = parts[0];
    let path = parts[1];

    let mut content_length = 0usize;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header == "\r\n" || header == "\n" {
            break;
        }
        let lower = header.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("content-length:") {
            content_length = rest.trim().parse::<usize>().unwrap_or(0);
        }
    }

    if method == "OPTIONS" {
        let resp = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\n\r\n";
        stream.write_all(resp.as_bytes())?;
        return Ok(());
    }

    if method == "GET" && (path == "/health" || path == "/status") {
        let snap = sample_snapshot_for_mcp(sys, opts);
        let body = serde_json::to_string(&json!({
            "status": "ok",
            "version": env!("CARGO_PKG_VERSION"),
            "ai_diagnostics": snap.ai_diagnostics
        }))
        .unwrap_or_default();
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(header.as_bytes())?;
        stream.write_all(body.as_bytes())?;
        return Ok(());
    }

    if method == "GET" && (path.starts_with("/sse") || path.starts_with("/mcp/stream")) {
        // An SSE stream lives as long as its client. Serve it on its own thread (with its own
        // sysinfo state) so that it does not block the JSON-RPC requests of other clients, and
        // cap the number of streams so that clients cannot pile up threads on the board.
        if SSE_STREAMS.fetch_add(1, Ordering::SeqCst) >= MAX_SSE_STREAMS {
            SSE_STREAMS.fetch_sub(1, Ordering::SeqCst);
            let busy = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nRetry-After: 5\r\nConnection: close\r\n\r\n";
            stream.write_all(busy.as_bytes())?;
            return Ok(());
        }
        let opts = opts.clone();
        let spawned = std::thread::Builder::new()
            .name("mcp-sse".to_string())
            .spawn(move || {
                let mut sys = System::new();
                sys.refresh_cpu_usage();
                sys.refresh_memory();
                let _ = serve_sse_stream(stream, &mut sys, &opts);
                SSE_STREAMS.fetch_sub(1, Ordering::SeqCst);
            });
        if spawned.is_err() {
            SSE_STREAMS.fetch_sub(1, Ordering::SeqCst);
        }
        return Ok(());
    }

    if method == "POST" {
        let mut body_buf = vec![0u8; content_length.min(1024 * 1024)];
        reader.read_exact(&mut body_buf)?;
        let body_str = String::from_utf8_lossy(&body_buf);
        let resp_val = match serde_json::from_str::<Value>(&body_str) {
            Ok(req) => handle_mcp_request(&req, sys, opts)
                .unwrap_or_else(|| json!({"jsonrpc": "2.0", "status": "accepted"})),
            Err(e) => json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("Parse error: {}", e) }
            }),
        };
        let resp_body = serde_json::to_string(&resp_val).unwrap_or_default();
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            resp_body.len()
        );
        stream.write_all(header.as_bytes())?;
        stream.write_all(resp_body.as_bytes())?;
        return Ok(());
    }

    let not_found = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    stream.write_all(not_found.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mcp_initialize_and_tools_list() {
        let mut sys = System::new();
        let opts = StreamOptions::default();

        let init_req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {}
        });
        let init_resp = handle_mcp_request(&init_req, &mut sys, &opts).unwrap();
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "ventop-ai");

        let tools_req = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        });
        let tools_resp = handle_mcp_request(&tools_req, &mut sys, &opts).unwrap();
        let tools = tools_resp["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 4);
        assert_eq!(tools[0]["name"], "get_ai_diagnostics");
        assert_eq!(tools[1]["name"], "get_telemetry_snapshot");
    }

    #[test]
    fn test_mcp_call_get_ai_diagnostics() {
        let mut sys = System::new();
        let opts = StreamOptions::default();

        let call_req = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "get_ai_diagnostics",
                "arguments": {}
            }
        });
        let resp = handle_mcp_request(&call_req, &mut sys, &opts).unwrap();
        assert_eq!(resp["result"]["isError"], false);
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("\"ai_diagnostics\""));
        assert!(text.contains("\"health_status\""));
    }
}
