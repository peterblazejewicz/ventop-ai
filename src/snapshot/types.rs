// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use serde::Serialize;

use crate::action_brain::ActionBrainSnapshot;
use crate::diagnostics::AiDiagnostics;
use crate::hardware::{
    AdrenoGpuMetrics, CpuCluster, HardwarePowerFan, MemoryTransferMetrics, NetworkSnapshot,
    PlatformRunFacts, StorageSnapshot, VentunoThermals,
};
use crate::hexagon::HexagonNpuSnapshot;
use crate::sysinfo_ext::{ProcessAffinityProfile, ZramInfo};

#[derive(Debug, Clone, Serialize)]
pub struct ProcessLifecycleEvent {
    pub event: &'static str,
    pub pid: u32,
    pub name: String,
    pub timestamp_unix_ms: u64,
}

#[derive(Serialize)]
pub struct VentopSnapshot {
    pub timestamp_unix: u64,
    pub timestamp_unix_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marker: Option<String>,
    pub run_facts: &'static PlatformRunFacts,
    pub host: HostInfo,
    pub cpu: CpuSnapshot,
    pub memory: MemorySnapshot,
    pub gpu: AdrenoGpuMetrics,
    pub hexagon_npu: HexagonNpuSnapshot,
    pub action_brain: ActionBrainSnapshot,
    pub thermals: VentunoThermals,
    pub power_fan: HardwarePowerFan,
    pub storage: StorageSnapshot,
    pub network: NetworkSnapshot,
    pub ai_diagnostics: AiDiagnostics,
    pub stats: StatsSnapshot,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracked_processes: Option<Vec<ProcessAffinityProfile>>,
    #[serde(default)]
    pub events: Vec<ProcessLifecycleEvent>,
}

#[derive(Clone, Serialize)]
pub struct HostInfo {
    pub board: String,
    pub soc: String,
    pub hostname: String,
    pub kernel: String,
    pub architecture: String,
    pub nsp_tops: u32,
    pub mcu_coprocessor: String,
}

#[derive(Serialize)]
pub struct CpuSnapshot {
    pub total_load_pct: f32,
    pub big_cluster_load_pct: f32,
    pub little_cluster_load_pct: f32,
    pub per_core_pct: Vec<f32>,
    pub per_core_freq_mhz: Vec<u32>,
    pub clusters: Vec<CpuCluster>,
    pub user_pct: f64,
    pub system_pct: f64,
    pub iowait_pct: f64,
    pub idle_pct: f64,
}

#[derive(Serialize)]
pub struct MemorySnapshot {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub free_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zram: Option<ZramInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfers: Option<MemoryTransferMetrics>,
}

#[derive(Serialize)]
pub struct StatsSnapshot {
    pub uptime_secs: u64,
    pub load_avg_1m: f64,
    pub load_avg_5m: f64,
    pub load_avg_15m: f64,
}

pub type ProcessSnapshot = ProcessAffinityProfile;
