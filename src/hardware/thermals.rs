// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use crate::file_cache::{read_cached_i32, resolve_sysfs_path};
use std::cell::Cell;
use std::collections::HashMap;
use std::fs;
use std::sync::Mutex;
use std::time::{Duration, Instant};

thread_local! {
    static OMIT_RAW_THERMALS: Cell<bool> = const { Cell::new(false) };
}

/// Run `f` with `VentunoThermals::raw_zones` serialized as `{}` on this thread.
pub fn with_omitted_raw_thermals<T>(f: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            OMIT_RAW_THERMALS.with(|c| c.set(self.0));
        }
    }
    let prev = OMIT_RAW_THERMALS.with(|c| c.replace(true));
    let _reset = Reset(prev);
    f()
}

fn serialize_raw_zones<S: serde::Serializer>(
    zones: &HashMap<String, i32>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::Serialize;
    if OMIT_RAW_THERMALS.with(|c| c.get()) {
        use serde::ser::SerializeMap;
        serializer.serialize_map(Some(0))?.end()
    } else {
        zones.serialize(serializer)
    }
}

/// A zone read that blocks this long (PMIC ADC zones over SPMI, about 2.5 ms each on the
/// Ventuno Q, against about 0.1 ms for a TSENS zone) marks the zone as slow.
const SLOW_ZONE_READ: Duration = Duration::from_millis(1);
/// Slow zones (board temperatures that change slowly) are re-read at most this often.
const SLOW_ZONE_TTL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
enum ThermalCategory {
    CpuGold,
    CpuSilver,
    Gpu,
    Npu,
    Ram,
    Pmic,
    Other,
}

fn classify_thermal_zone(type_str: &str) -> ThermalCategory {
    if type_str.starts_with("cpu-0-") || type_str.starts_with("cpuss-0-") {
        ThermalCategory::CpuGold
    } else if type_str.starts_with("cpu-1-") || type_str.starts_with("cpuss-1-") {
        ThermalCategory::CpuSilver
    } else if type_str.contains("gpu") {
        ThermalCategory::Gpu
    } else if type_str.starts_with("nsp-") {
        ThermalCategory::Npu
    } else if type_str.contains("ddrss") || type_str.contains("sdram") {
        ThermalCategory::Ram
    } else if type_str.contains("pmm86") || type_str.contains("pmic") {
        ThermalCategory::Pmic
    } else {
        ThermalCategory::Other
    }
}

struct ZoneEntry {
    type_str: String,
    temp_path: String,
    category: ThermalCategory,
    slow_cached: Option<(i32, Instant)>,
}

static THERMAL_STATE: Mutex<Option<Vec<ZoneEntry>>> = Mutex::new(None);

/// Consolidated thermal categories for Arduino Ventuno Q (condenses 48 TSENS zones)
#[derive(Debug, Clone, serde::Serialize)]
pub struct VentunoThermals {
    pub cpu_gold_celsius: Option<i32>,
    pub cpu_silver_celsius: Option<i32>,
    pub gpu_celsius: Option<i32>,
    pub npu_nsp_celsius: Option<i32>,
    pub ram_celsius: Option<i32>,
    pub pmic_board_celsius: Option<i32>,
    #[serde(serialize_with = "serialize_raw_zones")]
    pub raw_zones: HashMap<String, i32>,
}

fn discover_thermal_zones() -> Vec<(String, String)> {
    let mut zones = Vec::new();
    let thermal_dir = resolve_sysfs_path("/sys/class/thermal");
    if let Ok(entries) = fs::read_dir(thermal_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("thermal_zone") {
                continue;
            }
            let type_path = entry.path().join("type");
            let temp_path = entry.path().join("temp");
            if let Ok(t) = fs::read_to_string(&type_path) {
                let type_str = t.trim().to_string();
                if !type_str.is_empty() {
                    zones.push((type_str, temp_path.to_string_lossy().to_string()));
                }
            }
        }
    }
    zones
}

/// Filter and consolidate the 48 hardware thermal zones into 6 key operational metrics
pub fn get_consolidated_thermals() -> VentunoThermals {
    if crate::file_cache::is_default_sysfs_root() {
        static CACHE: std::sync::Mutex<Option<(VentunoThermals, std::time::Instant)>> =
            std::sync::Mutex::new(None);
        if let Ok(guard) = CACHE.lock() {
            if let Some((ref cached, ts)) = *guard {
                if crate::tick_cache::is_fresh(
                    ts,
                    std::time::Instant::now(),
                    crate::tick_cache::ONE_TICK,
                ) {
                    return cached.clone();
                }
            }
        }
        let fresh = edgetop_core::prof::time("thermals.read", read_consolidated_thermals_default);
        if let Ok(mut guard) = CACHE.lock() {
            *guard = Some((fresh.clone(), std::time::Instant::now()));
        }
        return fresh;
    }
    read_consolidated_thermals_inner()
}

fn accumulate_thermal_reading(
    category: ThermalCategory,
    temp_c: i32,
    cpu_gold_max: &mut Option<i32>,
    cpu_silver_max: &mut Option<i32>,
    gpu_max: &mut Option<i32>,
    npu_max: &mut Option<i32>,
    ram_max: &mut Option<i32>,
    pmic_max: &mut Option<i32>,
) {
    match category {
        ThermalCategory::CpuGold => {
            *cpu_gold_max = Some(cpu_gold_max.map_or(temp_c, |m| m.max(temp_c)))
        }
        ThermalCategory::CpuSilver => {
            *cpu_silver_max = Some(cpu_silver_max.map_or(temp_c, |m| m.max(temp_c)))
        }
        ThermalCategory::Gpu => *gpu_max = Some(gpu_max.map_or(temp_c, |m| m.max(temp_c))),
        ThermalCategory::Npu => *npu_max = Some(npu_max.map_or(temp_c, |m| m.max(temp_c))),
        ThermalCategory::Ram => *ram_max = Some(ram_max.map_or(temp_c, |m| m.max(temp_c))),
        ThermalCategory::Pmic => *pmic_max = Some(pmic_max.map_or(temp_c, |m| m.max(temp_c))),
        ThermalCategory::Other => {}
    }
}

fn read_consolidated_thermals_default() -> VentunoThermals {
    let mut state_guard = THERMAL_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let entries = state_guard.get_or_insert_with(|| {
        discover_thermal_zones()
            .into_iter()
            .map(|(type_str, temp_path)| {
                let category = classify_thermal_zone(&type_str);
                ZoneEntry {
                    type_str,
                    temp_path,
                    category,
                    slow_cached: None,
                }
            })
            .collect()
    });

    let mut raw_zones = HashMap::with_capacity(entries.len());
    let mut cpu_gold_max: Option<i32> = None;
    let mut cpu_silver_max: Option<i32> = None;
    let mut gpu_max: Option<i32> = None;
    let mut npu_max: Option<i32> = None;
    let mut ram_max: Option<i32> = None;
    let mut pmic_max: Option<i32> = None;

    for entry in entries.iter_mut() {
        let allow_slow_cache = !matches!(
            entry.category,
            ThermalCategory::CpuGold
                | ThermalCategory::CpuSilver
                | ThermalCategory::Gpu
                | ThermalCategory::Npu
        );
        let milli = if allow_slow_cache {
            if let Some((cached_milli, ts)) = entry.slow_cached {
                if ts.elapsed() < SLOW_ZONE_TTL {
                    Some(cached_milli)
                } else {
                    let started = Instant::now();
                    let fresh = read_cached_i32(&entry.temp_path);
                    if let Some(m) = fresh {
                        if started.elapsed() >= SLOW_ZONE_READ {
                            entry.slow_cached = Some((m, Instant::now()));
                        } else {
                            entry.slow_cached = None;
                        }
                    }
                    fresh
                }
            } else {
                let started = Instant::now();
                let fresh = read_cached_i32(&entry.temp_path);
                if let Some(m) = fresh {
                    if started.elapsed() >= SLOW_ZONE_READ {
                        entry.slow_cached = Some((m, Instant::now()));
                    }
                }
                fresh
            }
        } else {
            read_cached_i32(&entry.temp_path)
        };

        let Some(m) = milli else {
            continue;
        };
        let temp_c = m / 1000;
        raw_zones.insert(entry.type_str.clone(), temp_c);
        accumulate_thermal_reading(
            entry.category,
            temp_c,
            &mut cpu_gold_max,
            &mut cpu_silver_max,
            &mut gpu_max,
            &mut npu_max,
            &mut ram_max,
            &mut pmic_max,
        );
    }

    VentunoThermals {
        cpu_gold_celsius: cpu_gold_max,
        cpu_silver_celsius: cpu_silver_max,
        gpu_celsius: gpu_max,
        npu_nsp_celsius: npu_max,
        ram_celsius: ram_max,
        pmic_board_celsius: pmic_max,
        raw_zones,
    }
}

fn read_consolidated_thermals_inner() -> VentunoThermals {
    let mut raw_zones = HashMap::new();
    let mut cpu_gold_max: Option<i32> = None;
    let mut cpu_silver_max: Option<i32> = None;
    let mut gpu_max: Option<i32> = None;
    let mut npu_max: Option<i32> = None;
    let mut ram_max: Option<i32> = None;
    let mut pmic_max: Option<i32> = None;

    for (type_str, temp_path_str) in discover_thermal_zones() {
        let temp_c = if let Some(milli) = read_cached_i32(&temp_path_str) {
            milli / 1000
        } else {
            continue;
        };

        let category = classify_thermal_zone(&type_str);
        raw_zones.insert(type_str, temp_c);
        accumulate_thermal_reading(
            category,
            temp_c,
            &mut cpu_gold_max,
            &mut cpu_silver_max,
            &mut gpu_max,
            &mut npu_max,
            &mut ram_max,
            &mut pmic_max,
        );
    }

    VentunoThermals {
        cpu_gold_celsius: cpu_gold_max,
        cpu_silver_celsius: cpu_silver_max,
        gpu_celsius: gpu_max,
        npu_nsp_celsius: npu_max,
        ram_celsius: ram_max,
        pmic_board_celsius: pmic_max,
        raw_zones,
    }
}
