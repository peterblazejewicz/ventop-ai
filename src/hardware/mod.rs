// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

pub mod cpu;
pub mod facts;
pub mod gpu;
pub mod memory;
pub mod network;
pub mod power;
pub mod storage;
pub mod thermals;

pub use cpu::{
    get_core_cluster_label, get_cpu_architecture, get_cpu_clusters_with_load, get_cpu_frequencies,
    is_big_core, CpuCluster,
};
pub use facts::{get_board_name, get_platform_run_facts, get_soc_model, PlatformRunFacts};
pub use gpu::{get_adreno_gpu_metrics, AdrenoGpuMetrics};
pub use memory::{
    get_memory_transfer_metrics, reset_memory_transfer_tracker, MemoryTransferMetrics,
};
pub use network::{
    get_network_snapshot, reset_network_tracker, NetInterfaceMetrics, NetworkSnapshot,
};
pub use power::{
    calibrate_idle_baseline, get_hardware_power_fan, get_idle_baseline_watts,
    set_idle_baseline_watts, HardwarePowerFan,
};
pub use storage::{
    get_storage_snapshot, reset_storage_tracker, DriveMount, DriveSnapshot, PcieLink,
    StorageSnapshot,
};
pub use thermals::{get_consolidated_thermals, VentunoThermals};
