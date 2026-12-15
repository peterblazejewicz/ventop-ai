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

/// Last value of each slow zone: temp path -> (millidegrees, time of the read).
static SLOW_ZONES: Mutex<Option<HashMap<String, (i32, Instant)>>> = Mutex::new(None);

/// Read a zone temperature in millidegrees; slow zones are served from a short cache.
fn read_zone_milli(path: &str) -> Option<i32> {
    if !crate::file_cache::is_default_sysfs_root() {
        return read_cached_i32(path);
    }
    if let Ok(guard) = SLOW_ZONES.lock() {
        if let Some(&(milli, ts)) = guard.as_ref().and_then(|m| m.get(path)) {
            if ts.elapsed() < SLOW_ZONE_TTL {
                return Some(milli);
            }
        }
    }
    let started = Instant::now();
    let milli = read_cached_i32(path)?;
    let slow = started.elapsed() >= SLOW_ZONE_READ;
    if let Ok(mut guard) = SLOW_ZONES.lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        if slow {
            map.insert(path.to_string(), (milli, Instant::now()));
        } else {
            // A fast read (re)classifies the zone as fast, so a preempted read does not stick.
            map.remove(path);
        }
    }
    Some(milli)
}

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
                if ts.elapsed().as_millis() < 1000 {
                    return cached.clone();
                }
            }
        }
        let fresh = read_consolidated_thermals_inner();
        if let Ok(mut guard) = CACHE.lock() {
            *guard = Some((fresh.clone(), std::time::Instant::now()));
        }
        return fresh;
    }
    read_consolidated_thermals_inner()
}

fn read_consolidated_thermals_inner() -> VentunoThermals {
    let mut raw_zones = HashMap::new();
    let mut cpu_gold_max: Option<i32> = None;
    let mut cpu_silver_max: Option<i32> = None;
    let mut gpu_max: Option<i32> = None;
    let mut npu_max: Option<i32> = None;
    let mut ram_max: Option<i32> = None;
    let mut pmic_max: Option<i32> = None;

    let zones: Vec<(String, String)> = if crate::file_cache::is_default_sysfs_root() {
        static ZONES: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
        ZONES.get_or_init(discover_thermal_zones).clone()
    } else {
        discover_thermal_zones()
    };

    for (type_str, temp_path_str) in zones {
        let temp_c = if let Some(milli) = read_zone_milli(&temp_path_str) {
            milli / 1000
        } else {
            continue;
        };

        raw_zones.insert(type_str.clone(), temp_c);

        // Categorization logic:
        if type_str.starts_with("cpu-0-") || type_str.starts_with("cpuss-0-") {
            // Gold / Prime A78C cores
            cpu_gold_max = Some(cpu_gold_max.map_or(temp_c, |m| m.max(temp_c)));
        } else if type_str.starts_with("cpu-1-") || type_str.starts_with("cpuss-1-") {
            // Silver A55 cores
            cpu_silver_max = Some(cpu_silver_max.map_or(temp_c, |m| m.max(temp_c)));
        } else if type_str.contains("gpu") {
            // Adreno GPU
            gpu_max = Some(gpu_max.map_or(temp_c, |m| m.max(temp_c)));
        } else if type_str.starts_with("nsp-") {
            // Hexagon NPU / Neural Signal Processor
            npu_max = Some(npu_max.map_or(temp_c, |m| m.max(temp_c)));
        } else if type_str.contains("ddrss") || type_str.contains("sdram") {
            // LPDDR5 RAM
            ram_max = Some(ram_max.map_or(temp_c, |m| m.max(temp_c)));
        } else if type_str.contains("pmm86") || type_str.contains("pmic") {
            // PMIC / Board
            pmic_max = Some(pmic_max.map_or(temp_c, |m| m.max(temp_c)));
        }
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
