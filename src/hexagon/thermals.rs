// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use crate::file_cache::{read_cached_i32, read_cached_u32, resolve_sysfs_path};
use std::fs;

/// Multi-zone on-die silicon thermals for the Hexagon Neural Signal Processor (NSP)
#[derive(Debug, Clone, serde::Serialize, Default)]
pub struct NspSiliconThermals {
    pub core_vector_celsius: Option<i32>, // tz5, tz15 (nsp-0-0-*): Scalar threads & HVX units
    pub matrix_hmx_celsius: Option<i32>,  // tz6, tz18 (nsp-0-1-*): HMX Matrix Tensor engine
    pub vtcm_sram_celsius: Option<i32>,   // tz7, tz20 (nsp-0-2-*): VTCM on-chip memory
    pub peak_celsius: Option<i32>,
}

fn discover_cdsp_cooling_state_path() -> Option<String> {
    let thermal_dir = resolve_sysfs_path("/sys/class/thermal");
    if let Ok(entries) = fs::read_dir(thermal_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("cooling_device") {
                continue;
            }

            let type_path = entry.path().join("type");
            if let Ok(t) = fs::read_to_string(&type_path) {
                let trimmed = t.trim().to_lowercase();
                if trimmed == "cdsp:cdsp_sw"
                    || trimmed == "cdsp_sw"
                    || trimmed == "cdsp"
                    || trimmed.contains("cdsp")
                {
                    let state_path = entry.path().join("cur_state");
                    return Some(state_path.to_string_lossy().to_string());
                }
            }
        }
    }
    None
}

/// Read CDSP cooling/throttling state dynamically from /sys/class/thermal/cooling_device*
pub fn get_cdsp_throttle_state() -> Option<u32> {
    let state_path = if crate::file_cache::is_default_sysfs_root() {
        static COOLING_PATH: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        COOLING_PATH
            .get_or_init(discover_cdsp_cooling_state_path)
            .clone()
    } else {
        discover_cdsp_cooling_state_path()
    };
    state_path.and_then(|p| read_cached_u32(&p))
}

fn discover_nsp_thermal_zones() -> Vec<(String, String)> {
    let thermal_dir = resolve_sysfs_path("/sys/class/thermal");
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(&thermal_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("thermal_zone") {
                continue;
            }
            let type_path = entry.path().join("type");
            let temp_path = entry.path().join("temp");
            if let Ok(t) = fs::read_to_string(&type_path) {
                let type_str = t.trim().to_string();
                let type_lower = type_str.to_lowercase();
                if type_lower.starts_with("nsp-")
                    || type_lower.contains("cdsp")
                    || type_lower.contains("npu")
                {
                    out.push((type_str, temp_path.to_string_lossy().to_string()));
                }
            }
        }
    }
    out
}

/// Read multi-zone silicon temperatures dynamically for the NSP cluster
pub fn get_nsp_silicon_thermals() -> NspSiliconThermals {
    if crate::file_cache::is_default_sysfs_root() {
        static CACHE: std::sync::Mutex<Option<(NspSiliconThermals, std::time::Instant)>> =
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
        let fresh = read_nsp_silicon_thermals_inner();
        if let Ok(mut guard) = CACHE.lock() {
            *guard = Some((fresh.clone(), std::time::Instant::now()));
        }
        return fresh;
    }
    read_nsp_silicon_thermals_inner()
}

fn accumulate_nsp_zone(
    type_str: &str,
    temp_c: i32,
    core_max: &mut Option<i32>,
    matrix_max: &mut Option<i32>,
    vtcm_max: &mut Option<i32>,
    peak: &mut Option<i32>,
) {
    let type_lower = type_str.to_lowercase();
    *peak = Some(peak.map_or(temp_c, |p| p.max(temp_c)));

    if type_lower.contains("core")
        || type_lower.contains("vector")
        || type_str.contains("nsp-0-0")
        || type_str.contains("nsp-0-1")
    {
        *core_max = Some(core_max.map_or(temp_c, |m| m.max(temp_c)));
    } else if type_lower.contains("matrix")
        || type_lower.contains("hmx")
        || type_str.contains("nsp-0-2")
        || type_str.contains("nsp-1-0")
    {
        *matrix_max = Some(matrix_max.map_or(temp_c, |m| m.max(temp_c)));
    } else if type_lower.contains("vtcm")
        || type_lower.contains("sram")
        || type_str.contains("nsp-1-1")
    {
        *vtcm_max = Some(vtcm_max.map_or(temp_c, |m| m.max(temp_c)));
    }
}

/// Derive Hexagon NSP silicon thermals from already-read consolidated thermal `raw_zones`,
/// avoiding duplicate `/sys/class/thermal` reads on the same tick.
pub fn nsp_silicon_thermals_from_raw(
    raw_zones: &std::collections::HashMap<String, i32>,
) -> NspSiliconThermals {
    let mut core_max: Option<i32> = None;
    let mut matrix_max: Option<i32> = None;
    let mut vtcm_max: Option<i32> = None;
    let mut peak: Option<i32> = None;

    for (type_str, &temp_c) in raw_zones {
        let type_lower = type_str.to_lowercase();
        if type_lower.starts_with("nsp-")
            || type_lower.contains("cdsp")
            || type_lower.contains("npu")
        {
            accumulate_nsp_zone(
                type_str,
                temp_c,
                &mut core_max,
                &mut matrix_max,
                &mut vtcm_max,
                &mut peak,
            );
        }
    }

    NspSiliconThermals {
        core_vector_celsius: core_max,
        matrix_hmx_celsius: matrix_max,
        vtcm_sram_celsius: vtcm_max,
        peak_celsius: peak,
    }
}

fn read_nsp_silicon_thermals_inner() -> NspSiliconThermals {
    let mut core_max: Option<i32> = None;
    let mut matrix_max: Option<i32> = None;
    let mut vtcm_max: Option<i32> = None;
    let mut peak: Option<i32> = None;

    let zones: Vec<(String, String)> = if crate::file_cache::is_default_sysfs_root() {
        static NSP_ZONES: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
        NSP_ZONES.get_or_init(discover_nsp_thermal_zones).clone()
    } else {
        discover_nsp_thermal_zones()
    };

    for (type_str, temp_path_str) in zones {
        let temp_c = if let Some(milli) = read_cached_i32(&temp_path_str) {
            milli / 1000
        } else {
            continue;
        };

        accumulate_nsp_zone(
            &type_str,
            temp_c,
            &mut core_max,
            &mut matrix_max,
            &mut vtcm_max,
            &mut peak,
        );
    }

    NspSiliconThermals {
        core_vector_celsius: core_max,
        matrix_hmx_celsius: matrix_max,
        vtcm_sram_celsius: vtcm_max,
        peak_celsius: peak,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_cache::EnvGuard;

    #[test]
    fn test_dynamic_nsp_silicon_thermals_renumbered() {
        let temp_dir = std::env::temp_dir().join(format!("ventop_hex_tz_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let tz12 = temp_dir.join("sys/class/thermal/thermal_zone12");
        let tz13 = temp_dir.join("sys/class/thermal/thermal_zone13");
        let tz25 = temp_dir.join("sys/class/thermal/thermal_zone25");
        let tz0 = temp_dir.join("sys/class/thermal/thermal_zone0");
        std::fs::create_dir_all(&tz12).unwrap();
        std::fs::create_dir_all(&tz13).unwrap();
        std::fs::create_dir_all(&tz25).unwrap();
        std::fs::create_dir_all(&tz0).unwrap();

        std::fs::write(tz12.join("type"), "nsp-0-0-core\n").unwrap();
        std::fs::write(tz12.join("temp"), "42000\n").unwrap();

        std::fs::write(tz13.join("type"), "nsp-0-2-matrix\n").unwrap();
        std::fs::write(tz13.join("temp"), "46000\n").unwrap();

        std::fs::write(tz25.join("type"), "nsp-1-1-vtcm\n").unwrap();
        std::fs::write(tz25.join("temp"), "41000\n").unwrap();

        std::fs::write(tz0.join("type"), "cpu-0-gold\n").unwrap();
        std::fs::write(tz0.join("temp"), "55000\n").unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        let thermals = get_nsp_silicon_thermals();
        assert_eq!(thermals.core_vector_celsius, Some(42));
        assert_eq!(thermals.matrix_hmx_celsius, Some(46));
        assert_eq!(thermals.vtcm_sram_celsius, Some(41));
        assert_eq!(thermals.peak_celsius, Some(46));

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_dynamic_nsp_silicon_thermals_missing() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_hex_tz_missing_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        let thermals = get_nsp_silicon_thermals();
        assert_eq!(thermals.core_vector_celsius, None);
        assert_eq!(thermals.matrix_hmx_celsius, None);
        assert_eq!(thermals.vtcm_sram_celsius, None);
        assert_eq!(thermals.peak_celsius, None);

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_dynamic_cdsp_cooling_device_renumbered() {
        let temp_dir = std::env::temp_dir().join(format!("ventop_hex_cool_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let cd22 = temp_dir.join("sys/class/thermal/cooling_device22");
        std::fs::create_dir_all(&cd22).unwrap();

        std::fs::write(cd22.join("type"), "cdsp:cdsp_sw\n").unwrap();
        std::fs::write(cd22.join("cur_state"), "2\n").unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        assert_eq!(get_cdsp_throttle_state(), Some(2));

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_dynamic_cdsp_cooling_device_missing() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_hex_cool_missing_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        assert_eq!(get_cdsp_throttle_state(), None);

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_nsp_silicon_thermals_from_raw_matches_direct() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_hex_raw_match_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        for (idx, typ, val) in [
            (0, "cpu-0-0", "55000\n"),
            (5, "nsp-0-0-0-thermal", "42000\n"),
            (6, "nsp-0-2-0-thermal", "46000\n"),
            (7, "nsp-1-1-0-thermal", "41000\n"),
        ] {
            let tz = temp_dir.join(format!("sys/class/thermal/thermal_zone{}", idx));
            std::fs::create_dir_all(&tz).unwrap();
            std::fs::write(tz.join("type"), format!("{}\n", typ)).unwrap();
            std::fs::write(tz.join("temp"), val).unwrap();
        }

        let _guard = EnvGuard::set_root(&temp_dir);
        let consolidated = crate::hardware::get_consolidated_thermals();
        let direct = get_nsp_silicon_thermals();
        let derived = nsp_silicon_thermals_from_raw(&consolidated.raw_zones);

        assert_eq!(derived.core_vector_celsius, direct.core_vector_celsius);
        assert_eq!(derived.matrix_hmx_celsius, direct.matrix_hmx_celsius);
        assert_eq!(derived.vtcm_sram_celsius, direct.vtcm_sram_celsius);
        assert_eq!(derived.peak_celsius, direct.peak_celsius);

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
