// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use edgetop_core::SchemaField;

/// Return static JSON Schema for VentopSnapshot telemetry
pub fn get_schema_json() -> &'static str {
    r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "VentopSnapshot",
  "type": "object",
  "properties": {
    "timestamp_unix": { "type": "integer", "description": "Unix epoch timestamp in seconds" },
    "timestamp_unix_ms": { "type": "integer", "description": "Unix epoch timestamp in milliseconds" },
    "interval_ms": { "type": ["number", "null"], "description": "Measured stream tick interval in milliseconds" },
    "marker": { "type": ["string", "null"], "description": "Transient phase marker injected from --mark-file" },
    "run_facts": { "type": "object", "description": "Platform build hash, kernel version, dpkg firmware" },
    "host": { "type": "object", "description": "Board model, SoC, architecture, NPU TOPS rating" },
    "cpu": { "type": "object", "description": "Combined and per-core CPU utilization percentages and clusters" },
    "memory": { "type": "object", "description": "Total, used, free RAM and swap/zram statistics" },
    "gpu": { "type": "object", "description": "Adreno GPU devfreq clock, governor, and duty cycle" },
    "hexagon_npu": { "type": "object", "description": "Qualcomm Hexagon NPU states, VRAM, and FastRPC processes" },
    "action_brain": { "type": "object", "description": "STM32H5 MCU coprocessor telemetry, UART, and CAN-FD links" },
    "thermals": { "type": "object", "description": "Consolidated 6 thermal zones" },
    "power_fan": { "type": "object", "description": "TI INA232 hardware power and EMC2305 fan metrics" },
    "storage": { "type": "object", "description": "Root drive (flat fields: capacity, rootfs usage, IOPS, throughput, eMMC wear life_time) and drives[]: every built-in drive (eMMC, NVMe) with mounted filesystems and usage, I/O rates, NVMe temperature with its limits, and PCIe link" },
    "network": { "type": "object", "description": "Ethernet (end0) and WLAN (wlp3s0) link state, Wi-Fi RSSI/quality, and live RX/TX transfer rates" },
    "ai_diagnostics": { "type": "object", "description": "AI-focused diagnostic abstraction layer: health status, active bottlenecks, NPU state, thermal headroom, and tuning recommendations" },
    "stats": { "type": "object", "description": "System uptime and load averages" },
    "tracked_processes": { "type": ["array", "null"], "description": "Tracked processes with Big vs Little CPU allocation" },
    "events": { "type": "array", "description": "Process lifecycle events during this sample interval" }
  },
  "required": [
    "timestamp_unix",
    "timestamp_unix_ms",
    "run_facts",
    "host",
    "cpu",
    "memory",
    "gpu",
    "hexagon_npu",
    "action_brain",
    "thermals",
    "power_fan",
    "storage",
    "network",
    "ai_diagnostics",
    "stats",
    "events"
  ]
}"#
}

/// Field dictionary of the snapshot, printed by `--schema` (`edgetop_core::schema`).
pub const SCHEMA_FIELDS: &[SchemaField] = &[
    SchemaField {
        field: "FIELD",
        field_type: "TYPE",
        description: "DESCRIPTION",
    },
    SchemaField {
        field: "timestamp_unix",
        field_type: "u64",
        description: "Unix epoch timestamp in seconds",
    },
    SchemaField {
        field: "timestamp_unix_ms",
        field_type: "u64",
        description: "Unix epoch timestamp in milliseconds",
    },
    SchemaField {
        field: "interval_ms",
        field_type: "f64?",
        description: "Measured stream tick interval in milliseconds",
    },
    SchemaField {
        field: "marker",
        field_type: "string?",
        description: "Transient phase marker injected from --mark-file into .marker",
    },
    SchemaField {
        field: "run_facts",
        field_type: "object",
        description: "Platform build hash, kernel version, dpkg firmware",
    },
    SchemaField {
        field: "host",
        field_type: "object",
        description: "Board model, SoC, architecture, NPU TOPS rating",
    },
    SchemaField {
        field: "cpu.total_load_pct",
        field_type: "f32",
        description: "Combined 8-core CPU utilization percentage",
    },
    SchemaField {
        field: "cpu.big_cluster_load_pct",
        field_type: "f32",
        description: "Gold+Prime cluster load (A78C cores 0-3)",
    },
    SchemaField {
        field: "cpu.little_cluster_load_pct",
        field_type: "f32",
        description: "Silver cluster load (A55 cores 4-7)",
    },
    SchemaField {
        field: "cpu.per_core_pct",
        field_type: "array",
        description: "Individual CPU core utilization percentages [0..7]",
    },
    SchemaField {
        field: "cpu.per_core_freq_mhz",
        field_type: "array",
        description: "Live scaling frequencies per core in MHz",
    },
    SchemaField {
        field: "cpu.clusters[]",
        field_type: "array",
        description: "Cluster topology (frequencies, governors, load)",
    },
    SchemaField {
        field: "cpu.user_pct",
        field_type: "f64",
        description: "Interval CPU user space utilization % (delta; sums to 100%)",
    },
    SchemaField {
        field: "cpu.system_pct",
        field_type: "f64",
        description: "Interval CPU kernel & interrupt % (delta; sums to 100%)",
    },
    SchemaField {
        field: "cpu.iowait_pct",
        field_type: "f64",
        description: "Interval CPU I/O wait % (delta; sums to 100%)",
    },
    SchemaField {
        field: "cpu.idle_pct",
        field_type: "f64",
        description: "Interval CPU idle % (delta; sums to 100%)",
    },
    SchemaField {
        field: "memory.total_bytes",
        field_type: "u64",
        description: "Total physical system RAM in bytes",
    },
    SchemaField {
        field: "memory.used_bytes",
        field_type: "u64",
        description: "Physical RAM allocated excluding page cache",
    },
    SchemaField {
        field: "memory.available_bytes",
        field_type: "u64",
        description: "Available memory from /proc/meminfo MemAvailable",
    },
    SchemaField {
        field: "memory.free_bytes",
        field_type: "u64",
        description: "Completely unallocated physical RAM in bytes",
    },
    SchemaField {
        field: "memory.swap_total_bytes",
        field_type: "u64",
        description: "Total swap space in bytes",
    },
    SchemaField {
        field: "memory.swap_used_bytes",
        field_type: "u64",
        description: "Allocated swap space in bytes",
    },
    SchemaField {
        field: "memory.zram",
        field_type: "object?",
        description: "ZRAM compressed RAM block device statistics",
    },
    SchemaField {
        field: "memory.transfers",
        field_type: "object?",
        description: "Page in/out KB/s, page faults/s, PSI stalls, and Qualcomm ICC DDR bandwidth",
    },
    SchemaField {
        field: "gpu.cur_freq_mhz",
        field_type: "u32?",
        description: "Adreno 623 GPU devfreq clock in MHz",
    },
    SchemaField {
        field: "gpu.governor",
        field_type: "string?",
        description: "Adreno GPU devfreq scaling governor",
    },
    SchemaField {
        field: "gpu.available_frequencies_mhz",
        field_type: "array",
        description: "Supported GPU devfreq clock steps in MHz",
    },
    SchemaField {
        field: "gpu.duty_cycle_pct",
        field_type: "f32?",
        description: "Adreno GPU active processing duty cycle percentage",
    },
    SchemaField {
        field: "gpu.vram_used_mb",
        field_type: "u64?",
        description: "Adreno GPU DRM GEM/MSM memory allocation in MB",
    },
    SchemaField {
        field: "hexagon_npu.remoteproc_state",
        field_type: "string",
        description: "Qualcomm CDSP remoteproc state (running/offline)",
    },
    SchemaField {
        field: "hexagon_npu.activity_status",
        field_type: "string",
        description: "Inference state (Idle / Offline / Active (Token Generation) / Active (Prompt Processing))",
    },
    SchemaField {
        field: "hexagon_npu.activity_source",
        field_type: "string",
        description: "'engine_slots' (HTTP /slots) or 'hardware_heuristics'",
    },
    SchemaField {
        field: "hexagon_npu.polling_cpu_pct",
        field_type: "f32",
        description: "Host CPU % spent in dspqueue polling thread (0.0=idle)",
    },
    SchemaField {
        field: "hexagon_npu.power_above_idle_w",
        field_type: "f64",
        description: "Live power delta above idle baseline in Watts (>= 0.0)",
    },
    SchemaField {
        field: "hexagon_npu.power_idle_baseline_w",
        field_type: "f64",
        description: "Board idle power baseline in Watts (default 11.3 W)",
    },
    SchemaField {
        field: "hexagon_npu.dma_buf_allocated_mb",
        field_type: "u64?",
        description: "Exact DMA-BUF CDSP context allocation in MB (from debugfs)",
    },
    SchemaField {
        field: "hexagon_npu.vram_allocated_mb",
        field_type: "u64?",
        description: "VRAM allocation in MB (DMA-BUF or genuine client RSS)",
    },
    SchemaField {
        field: "hexagon_npu.vram_is_estimated",
        field_type: "bool",
        description: "True if VRAM reflects unprivileged process RSS",
    },
    SchemaField {
        field: "hexagon_npu.throttle_level",
        field_type: "u32?",
        description: "CDSP thermal cooling throttling level (0..4; null if absent)",
    },
    SchemaField {
        field: "hexagon_npu.silicon_thermals",
        field_type: "object",
        description: "Multi-zone thermals: vector core, HMX matrix, VTCM",
    },
    SchemaField {
        field: "hexagon_npu.active_processes[]",
        field_type: "array",
        description: "Genuine FastRPC CDSP workloads (excluding system daemons)",
    },
    SchemaField {
        field: "action_brain.mcu_model",
        field_type: "string",
        description: "Coprocessor model (STM32H5F5 Arm Cortex-M33 @ 250MHz)",
    },
    SchemaField {
        field: "action_brain.serial_device",
        field_type: "string",
        description: "STM32H5 CDC-ACM serial link (/dev/ttySTM0 or Not Connected)",
    },
    SchemaField {
        field: "action_brain.router_socket_active",
        field_type: "bool",
        description: "arduino-router.service unix socket active listener",
    },
    SchemaField {
        field: "action_brain.can_interfaces[]",
        field_type: "array",
        description: "CAN-FD network link states (can0, can1, can2)",
    },
    SchemaField {
        field: "thermals",
        field_type: "object",
        description: "Consolidated 6 thermal zones (Gold, Silver, GPU, NPU)",
    },
    SchemaField {
        field: "power_fan.board_power_watts",
        field_type: "f64?",
        description: "TI INA232 hardware board power in Watts",
    },
    SchemaField {
        field: "power_fan.power_above_idle_watts",
        field_type: "f64",
        description: "Board power delta above idle baseline in Watts (>= 0.0)",
    },
    SchemaField {
        field: "power_fan.board_voltage_v",
        field_type: "f64?",
        description: "TI INA232 live bus voltage in Volts",
    },
    SchemaField {
        field: "power_fan.board_current_a",
        field_type: "f64?",
        description: "TI INA232 live bus current in Amperes",
    },
    SchemaField {
        field: "power_fan.fan_rpm",
        field_type: "u32?",
        description: "EMC2305 PWM cooling fan speed in RPM",
    },
    SchemaField {
        field: "storage.primary_device",
        field_type: "string",
        description: "Root drive (eMMC mmcblk0); the flat storage.* fields give its capacity, / usage (root_*), read/write bytes/s, IOPS, util%, eMMC wear",
    },
    SchemaField {
        field: "storage.drives[]",
        field_type: "array",
        description: "Every built-in drive (eMMC mmcblk0, NVMe nvme0n1 at /data): kind, model, capacity, mounts[] (mount_point, used/total bytes, used_pct), read/write bytes/s, IOPS, util%; NVMe adds firmware, temp_c with temp_max_c/temp_crit_c (refreshed every 10 s) and pcie_link (speed, width, max, degraded)",
    },
    SchemaField {
        field: "network.interfaces[]",
        field_type: "array",
        description: "Ethernet (end0) & Wi-Fi (wlp3s0) link speed, RSSI, and RX/TX transfer rates",
    },
    SchemaField {
        field: "ai_diagnostics",
        field_type: "object",
        description: "Synthesized AI health status, active bottlenecks, NPU state, and recommendations",
    },
    SchemaField {
        field: "stats.uptime_secs",
        field_type: "u64",
        description: "System uptime in seconds (/proc/uptime)",
    },
    SchemaField {
        field: "stats.load_avg_1m",
        field_type: "f64",
        description: "1-minute load average (/proc/loadavg)",
    },
    SchemaField {
        field: "stats.load_avg_5m",
        field_type: "f64",
        description: "5-minute load average (/proc/loadavg)",
    },
    SchemaField {
        field: "stats.load_avg_15m",
        field_type: "f64",
        description: "15-minute load average (/proc/loadavg)",
    },
    SchemaField {
        field: "tracked_processes[]",
        field_type: "array?",
        description: "Processes tracked via --proc with Big vs Little CPU %",
    },
    SchemaField {
        field: "events[]",
        field_type: "array",
        description: "Process lifecycle transitions (started/exited PIDs) in tick",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_schema_completeness_dictionary() {
        assert_eq!(SCHEMA_FIELDS.len(), 62);
        for top in [
            "cpu.total_load_pct",
            "hexagon_npu.active_processes[]",
            "storage.drives[]",
            "events[]",
        ] {
            assert!(SCHEMA_FIELDS.iter().any(|f| f.field == top), "{top}");
        }
    }

    /// True when `path` (dot-separated keys, `[]` = first element of an array) resolves in
    /// `value`.
    fn resolves(value: &serde_json::Value, path: &str) -> bool {
        let mut cur = value;
        for seg in path.split('.') {
            let (key, is_array) = match seg.strip_suffix("[]") {
                Some(key) => (key, true),
                None => (seg, false),
            };
            let Some(next) = cur.get(key) else {
                return false;
            };
            cur = if is_array {
                match next.as_array().and_then(|a| a.first()) {
                    Some(first) => first,
                    None => return false,
                }
            } else {
                next
            };
        }
        true
    }

    /// The three hand-kept lists must agree: the fields of `VentopSnapshot` (serialized from a
    /// fixture with every field set), the properties of `get_schema_json`, and `SCHEMA_FIELDS`.
    #[test]
    fn test_schema_lists_match_the_serialized_snapshot() {
        let snapshot = serde_json::to_value(crate::test_support::fixture_snapshot()).unwrap();
        let schema: serde_json::Value = serde_json::from_str(get_schema_json()).unwrap();
        let properties = schema["properties"].as_object().expect("properties");

        let mut keys: Vec<&str> = snapshot
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let mut props: Vec<&str> = properties.keys().map(String::as_str).collect();
        keys.sort_unstable();
        props.sort_unstable();
        assert_eq!(keys, props, "snapshot fields vs schema properties");

        for required in schema["required"].as_array().expect("required") {
            let name = required.as_str().unwrap();
            assert!(
                properties.contains_key(name),
                "required {name} is not a property"
            );
        }

        // Entry 0 is the "FIELD" / "TYPE" header row of the dictionary table.
        for f in &SCHEMA_FIELDS[1..] {
            assert!(
                resolves(&snapshot, f.field),
                "SCHEMA_FIELDS path {} does not resolve",
                f.field
            );
        }

        // Every schema property is described by at least one SCHEMA_FIELDS entry.
        for prop in props {
            let covered = SCHEMA_FIELDS[1..].iter().any(|f| {
                f.field == prop
                    || f.field.starts_with(&format!("{prop}."))
                    || f.field == format!("{prop}[]")
            });
            assert!(covered, "property {prop} has no SCHEMA_FIELDS entry");
        }
    }

    #[test]
    fn test_get_schema_json_validity() {
        let schema_str = get_schema_json();
        let v: serde_json::Value =
            serde_json::from_str(schema_str).expect("schema must be valid JSON");
        assert_eq!(v["title"], "VentopSnapshot");
        assert!(v["properties"]["hexagon_npu"].is_object());
    }
}
