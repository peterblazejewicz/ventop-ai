// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

use crate::file_cache::{read_cached_u32, resolve_sysfs_path};
use edgetop_core::prof;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Hardware power and fan metrics from INA232 and EMC2305 hwmon sensors
#[derive(Debug, Clone, serde::Serialize, Default)]
pub struct HardwarePowerFan {
    pub fan_rpm: Option<u32>,
    pub fan_device: Option<String>,
    pub board_power_watts: Option<f64>,
    pub idle_baseline_watts: f64,
    pub power_above_idle_watts: f64,
    pub board_voltage_v: Option<f64>,
    pub board_current_a: Option<f64>,
    pub power_device: Option<String>,
}

static IDLE_BASELINE_BITS: AtomicU64 = AtomicU64::new(0x402699999999999au64); // 11.3_f64.to_bits()

/// Maximum physically sane fan RPM ceiling.
/// Guards against 0xFFFF (65535) tach register saturation or EMI spikes on floating tachometer pins.
const MAX_SANE_FAN_RPM: u32 = 30_000;

/// Override the default board idle baseline power in Watts
pub fn set_idle_baseline_watts(val: f64) {
    IDLE_BASELINE_BITS.store(val.to_bits(), Ordering::Relaxed);
}

/// Retrieve the active board idle baseline power in Watts
pub fn get_idle_baseline_watts() -> f64 {
    f64::from_bits(IDLE_BASELINE_BITS.load(Ordering::Relaxed))
}

/// Parse a numeric channel index from a hwmon `<kind><N>` prefix (after stripping `_input`).
fn parse_hwmon_channel(prefix: &str, kind: &str) -> Option<u32> {
    let digits = prefix.strip_prefix(kind)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u32>().ok()
}

#[derive(Default)]
struct HwmonDeviceReadings {
    fan_rpm: Option<u32>,
    power_uw: Option<u32>,
    volt_mv: Option<u32>,
    curr_ma: Option<u32>,
}

fn list_hwmon_input_prefixes(path: &Path) -> Vec<(String, String)> {
    if crate::file_cache::is_default_sysfs_root() {
        type HwmonInputMap = std::collections::HashMap<PathBuf, Vec<(String, String)>>;
        static DIR_CACHE: std::sync::Mutex<Option<HwmonInputMap>> = std::sync::Mutex::new(None);
        let mut guard = DIR_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(std::collections::HashMap::new);
        if let Some(cached) = map.get(path) {
            return cached.clone();
        }
        let discovered = scan_hwmon_input_prefixes_uncached(path);
        map.insert(path.to_path_buf(), discovered.clone());
        return discovered;
    }
    scan_hwmon_input_prefixes_uncached(path)
}

fn scan_hwmon_input_prefixes_uncached(path: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(dir_entries) = fs::read_dir(path) {
        for entry in dir_entries.flatten() {
            let f_name = entry.file_name().to_string_lossy().to_string();
            if let Some(prefix) = f_name.strip_suffix("_input") {
                out.push((
                    prefix.to_string(),
                    entry.path().to_string_lossy().to_string(),
                ));
            }
        }
    }
    out
}

/// Scan a single `hwmon*` device directory in one pass for fan and/or power channels.
fn scan_hwmon_device_dir(path: &Path, scan_fan: bool, scan_power: bool) -> HwmonDeviceReadings {
    let mut readings = HwmonDeviceReadings::default();
    if !scan_fan && !scan_power {
        return readings;
    }

    let mut found_bus_volt_mv: Option<u32> = None;
    let mut found_shunt_volt_mv: Option<u32> = None;

    let prefixes = list_hwmon_input_prefixes(path);
    // Every hwmon read on the board is an I2C transfer (about 3 ms on the INA232): skip the
    // shunt voltage `in0` when a bus voltage channel `in1..` exists, as only the bus one is used.
    let has_bus_volt = prefixes
        .iter()
        .any(|(p, _)| matches!(parse_hwmon_channel(p, "in"), Some(ch) if ch >= 1));

    for (prefix, entry_path_str) in prefixes {
        if scan_fan && matches!(parse_hwmon_channel(&prefix, "fan"), Some(ch) if ch >= 1) {
            if let Some(rpm) = read_cached_u32(&entry_path_str) {
                if rpm > MAX_SANE_FAN_RPM {
                    continue;
                }
                if rpm > 0 {
                    let fault_path = path.join(format!("{}_fault", prefix));
                    if let Some(fault) = read_cached_u32(&fault_path.to_string_lossy()) {
                        if fault != 0 {
                            continue;
                        }
                    }
                }
                readings.fan_rpm = Some(readings.fan_rpm.map_or(rpm, |prev| prev.max(rpm)));
            }
        } else if scan_power {
            if matches!(parse_hwmon_channel(&prefix, "power"), Some(ch) if ch >= 1) {
                if let Some(uw) = read_cached_u32(&entry_path_str) {
                    readings.power_uw = Some(readings.power_uw.map_or(uw, |prev| prev.max(uw)));
                }
            } else if let Some(ch) = parse_hwmon_channel(&prefix, "in") {
                if ch == 0 && has_bus_volt {
                    continue;
                }
                if let Some(mv) = read_cached_u32(&entry_path_str) {
                    if ch == 0 {
                        // in0_input on INA2xx/INA232 is shunt voltage across the sense resistor;
                        // only use as a fallback when no bus voltage channel (in[1..]_input) exists.
                        found_shunt_volt_mv =
                            Some(found_shunt_volt_mv.map_or(mv, |prev| prev.max(mv)));
                    } else {
                        found_bus_volt_mv = Some(found_bus_volt_mv.map_or(mv, |prev| prev.max(mv)));
                    }
                }
            } else if matches!(parse_hwmon_channel(&prefix, "curr"), Some(ch) if ch >= 1) {
                if let Some(ma) = read_cached_u32(&entry_path_str) {
                    readings.curr_ma = Some(readings.curr_ma.map_or(ma, |prev| prev.max(ma)));
                }
            }
        }
    }

    readings.volt_mv = found_bus_volt_mv.or(found_shunt_volt_mv);
    readings
}

fn discover_hwmon_devices() -> Vec<(PathBuf, String)> {
    let hwmon_dir = resolve_sysfs_path("/sys/class/hwmon");
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(hwmon_dir) {
        let mut sorted_entries: Vec<_> = entries.flatten().collect();
        sorted_entries.sort_by_key(|e| e.file_name());
        for entry in sorted_entries {
            let path = entry.path();
            let name_path = path.join("name");
            let dev_name = fs::read_to_string(&name_path)
                .unwrap_or_default()
                .trim()
                .to_string();
            out.push((path, dev_name));
        }
    }
    out
}

struct FanDevicePlan {
    priority: u8,
    device_name: String,
    channels: Vec<(String, String)>, // (fanN_input, fanN_fault)
}

struct PowerDevicePlan {
    priority: u8,
    device_name: String,
    power_inputs: Vec<String>,
    volt_inputs: Vec<String>,
    curr_inputs: Vec<String>,
}

struct StaticHwmonPlan {
    fan_candidates: Vec<FanDevicePlan>,
    power_candidates: Vec<PowerDevicePlan>,
}

fn discover_static_hwmon_plan() -> StaticHwmonPlan {
    let devices = discover_hwmon_devices();
    let mut fan_candidates = Vec::new();
    let mut power_candidates = Vec::new();

    for (path, dev_name) in devices {
        let dev_name_lower = dev_name.to_lowercase();
        let fan_priority = if dev_name_lower.contains("emc") {
            3
        } else if dev_name_lower.contains("fan") {
            2
        } else {
            0
        };
        let power_priority = if dev_name_lower.contains("ina232") || dev_name_lower.contains("ina2")
        {
            2
        } else if dev_name_lower.contains("ina") || dev_name_lower.contains("power") {
            1
        } else {
            0
        };

        if fan_priority == 0 && power_priority == 0 {
            continue;
        }

        let prefixes = scan_hwmon_input_prefixes_uncached(&path);

        let mut f_channels = Vec::new();
        let mut p_in = Vec::new();
        let mut v_in = Vec::new();
        let mut c_in = Vec::new();
        let has_bus_volt = prefixes
            .iter()
            .any(|(p, _)| matches!(parse_hwmon_channel(p, "in"), Some(ch) if ch >= 1));

        for (prefix, input_path) in prefixes {
            if matches!(parse_hwmon_channel(&prefix, "fan"), Some(ch) if ch >= 1) {
                let fault_path = path.join(format!("{}_fault", prefix));
                f_channels.push((input_path, fault_path.to_string_lossy().to_string()));
            } else if power_priority > 0 {
                if matches!(parse_hwmon_channel(&prefix, "power"), Some(ch) if ch >= 1) {
                    p_in.push(input_path);
                } else if let Some(ch) = parse_hwmon_channel(&prefix, "in") {
                    if ch == 0 && has_bus_volt {
                        continue;
                    }
                    v_in.push(input_path);
                } else if matches!(parse_hwmon_channel(&prefix, "curr"), Some(ch) if ch >= 1) {
                    c_in.push(input_path);
                }
            }
        }

        if !f_channels.is_empty() {
            fan_candidates.push(FanDevicePlan {
                priority: if fan_priority > 0 { fan_priority } else { 1 },
                device_name: if !dev_name.is_empty() {
                    dev_name.clone()
                } else {
                    "fan".to_string()
                },
                channels: f_channels,
            });
        }

        if power_priority > 0 && !p_in.is_empty() {
            power_candidates.push(PowerDevicePlan {
                priority: power_priority,
                device_name: dev_name,
                power_inputs: p_in,
                volt_inputs: v_in,
                curr_inputs: c_in,
            });
        }
    }

    // If no dedicated fan controller (>= 2) exists, scan generic hwmon directories as fallback (priority 1).
    if !fan_candidates.iter().any(|c| c.priority >= 2) {
        for (path, dev_name) in discover_hwmon_devices() {
            let dev_name_lower = dev_name.to_lowercase();
            if dev_name_lower.contains("emc")
                || dev_name_lower.contains("fan")
                || dev_name_lower.contains("ina")
                || dev_name_lower.contains("power")
                || dev_name_lower.contains("tsens")
            {
                continue;
            }
            let prefixes = scan_hwmon_input_prefixes_uncached(&path);
            let mut f_channels = Vec::new();
            for (prefix, input_path) in prefixes {
                if matches!(parse_hwmon_channel(&prefix, "fan"), Some(ch) if ch >= 1) {
                    let fault_path = path.join(format!("{}_fault", prefix));
                    f_channels.push((input_path, fault_path.to_string_lossy().to_string()));
                }
            }
            if !f_channels.is_empty() {
                fan_candidates.push(FanDevicePlan {
                    priority: 1,
                    device_name: if !dev_name.is_empty() {
                        dev_name
                    } else {
                        "fan".to_string()
                    },
                    channels: f_channels,
                });
            }
        }
    }

    fan_candidates.sort_by_key(|a| std::cmp::Reverse(a.priority));
    power_candidates.sort_by_key(|a| std::cmp::Reverse(a.priority));

    StaticHwmonPlan {
        fan_candidates,
        power_candidates,
    }
}

struct FanCacheState {
    rpm: Option<u32>,
    device: Option<String>,
    ts: std::time::Instant,
    /// `(candidate_index, channel_index)` when a single spinning fan channel is active.
    active_channel: Option<(usize, usize)>,
    last_full_scan: std::time::Instant,
}

/// Each hwmon attribute read is one I2C transaction: the EMC2305 is on a GPIO bit-banged bus
/// (about 0.6-0.7 ms of busy CPU per read), the INA232 on a GENI I2C controller.
fn read_fan_channel(input_path: &str, fault_path: &str) -> Option<u32> {
    let rpm = prof::time("power.fan_input", || read_cached_u32(input_path))?;
    if rpm > MAX_SANE_FAN_RPM {
        return None;
    }
    if rpm > 0 {
        if let Some(fault) = prof::time("power.fan_fault", || read_cached_u32(fault_path)) {
            if fault != 0 {
                return None;
            }
        }
    }
    Some(rpm)
}

fn read_hardware_power_fan_default() -> HardwarePowerFan {
    static CACHE: std::sync::Mutex<Option<(HardwarePowerFan, std::time::Instant)>> =
        std::sync::Mutex::new(None);
    if let Ok(guard) = CACHE.lock() {
        if let Some((ref cached, ts)) = *guard {
            if ts.elapsed().as_millis() < 500 {
                let mut out = cached.clone();
                let baseline = get_idle_baseline_watts();
                out.idle_baseline_watts = baseline;
                out.power_above_idle_watts = out
                    .board_power_watts
                    .map(|w| ((w - baseline).max(0.0) * 100.0).round() / 100.0)
                    .unwrap_or(0.0);
                return out;
            }
        }
    }

    static HWMON_PLAN: std::sync::OnceLock<StaticHwmonPlan> = std::sync::OnceLock::new();
    let plan = HWMON_PLAN.get_or_init(|| prof::time("power.plan", discover_static_hwmon_plan));

    static FAN_CACHE: std::sync::Mutex<Option<FanCacheState>> = std::sync::Mutex::new(None);

    let mut result = HardwarePowerFan::default();

    let (fan_rpm, fan_device) = {
        let mut fguard = FAN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        refresh_fan_state(
            &plan.fan_candidates,
            &mut fguard,
            std::time::Instant::now(),
            read_fan_channel,
        )
    };

    result.fan_rpm = fan_rpm;
    result.fan_device = fan_device;

    let mut best_power_prio = 0u8;
    let mut best_power_uw = 0u32;
    for cand in &plan.power_candidates {
        if cand.priority < best_power_prio {
            break;
        }
        let mut best_mv: Option<u32> = None;
        for v in &cand.volt_inputs {
            if let Some(mv) = prof::time("power.ina_volt", || read_cached_u32(v)) {
                best_mv = Some(best_mv.map_or(mv, |prev| prev.max(mv)));
            }
        }
        let mut best_ma: Option<u32> = None;
        for c in &cand.curr_inputs {
            if let Some(ma) = prof::time("power.ina_curr", || read_cached_u32(c)) {
                best_ma = Some(best_ma.map_or(ma, |prev| prev.max(ma)));
            }
        }
        // Each attribute read is one I2C transaction (1.5-3 ms on the GENI bus): derive power as
        // bus voltage x current, rounded to 1 mW, and read `powerN_input` only when either is
        // missing. The INA232 computes its power register from the same two values, in 40 mW steps.
        let dev_uw = match (best_mv, best_ma) {
            (Some(mv), Some(ma)) => Some(vi_power_mw(mv, ma).saturating_mul(1000)),
            _ => {
                let mut dev_uw: Option<u32> = None;
                for p in &cand.power_inputs {
                    if let Some(uw) = prof::time("power.ina_power", || read_cached_u32(p)) {
                        dev_uw = Some(dev_uw.map_or(uw, |prev| prev.max(uw)));
                    }
                }
                dev_uw
            }
        };
        if let Some(uw) = dev_uw {
            let should_replace = cand.priority > best_power_prio
                || (cand.priority == best_power_prio
                    && (result.board_power_watts.is_none() || uw > best_power_uw));
            if should_replace {
                best_power_prio = cand.priority;
                best_power_uw = uw;
                result.board_power_watts = Some(uw as f64 / 1_000_000.0);
                result.power_device = Some(cand.device_name.clone());
                result.board_voltage_v = best_mv.map(|mv| mv as f64 / 1_000.0);
                result.board_current_a = best_ma.map(|ma| ma as f64 / 1_000.0);
            }
        }
    }

    let baseline = get_idle_baseline_watts();
    result.idle_baseline_watts = baseline;
    result.power_above_idle_watts = result
        .board_power_watts
        .map(|w| ((w - baseline).max(0.0) * 100.0).round() / 100.0)
        .unwrap_or(0.0);

    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some((result.clone(), std::time::Instant::now()));
    }
    result
}

/// Board power in mW from bus voltage (mV) and current (mA), rounded half up to 1 mW
/// (mV x mA = uW). The reported watts are this value / 1000, so no uW digits are shown.
fn vi_power_mw(mv: u32, ma: u32) -> u32 {
    u32::try_from((u64::from(mv) * u64::from(ma) + 500) / 1000).unwrap_or(u32::MAX)
}

/// Fan value lifetime: a read value is reused for 3 s.
const FAN_TTL_MS: u128 = 3000;
/// All channels of all fan devices are read at least this often.
const FULL_FAN_RESCAN_SECS: u64 = 15;

/// Fan speed for one collect, from the cache or from hwmon reads (`read` = `read_fan_channel`,
/// one or two I2C transactions per channel). Rules, after the 3 s value lifetime:
/// - one channel spins (single top-priority fan device): read only that channel; a stop or
///   fault there triggers a full scan at once;
/// - the last full scan read 0 RPM on every channel (fan stopped, X26-a): no reads until the
///   next full scan, so a fan start is reported at most `FULL_FAN_RESCAN_SECS` (plus one
///   collect) late; the kernel's thermal governor controls the fan, this only delays the report;
/// - otherwise, or `FULL_FAN_RESCAN_SECS` after the last full scan: read all channels.
fn refresh_fan_state(
    fans: &[FanDevicePlan],
    fguard: &mut Option<FanCacheState>,
    now: std::time::Instant,
    mut read: impl FnMut(&str, &str) -> Option<u32>,
) -> (Option<u32>, Option<String>) {
    let Some(state) = fguard.as_ref() else {
        return scan_all_fan_channels_and_cache(fans, fguard, now, &mut read);
    };
    if now.duration_since(state.ts).as_millis() < FAN_TTL_MS {
        return (state.rpm, state.device.clone());
    }
    let last_full_scan = state.last_full_scan;
    if now.duration_since(last_full_scan).as_secs() >= FULL_FAN_RESCAN_SECS {
        return scan_all_fan_channels_and_cache(fans, fguard, now, &mut read);
    }
    let Some((cand_idx, ch_idx)) = state.active_channel else {
        if state.rpm == Some(0) {
            return (state.rpm, state.device.clone());
        }
        return scan_all_fan_channels_and_cache(fans, fguard, now, &mut read);
    };
    // Fast-path only when there is a single fan device at the winning priority (e.g. Ventuno Q's single EMC2305)
    let single_top_dev = fans
        .get(cand_idx)
        .is_some_and(|c| fans.iter().filter(|o| o.priority >= c.priority).count() == 1);
    let channel = fans.get(cand_idx).and_then(|c| c.channels.get(ch_idx));
    if let (true, Some((inp, flt))) = (single_top_dev, channel) {
        let fast = prof::time("power.fan_fast", || read(inp, flt));
        if let Some(rpm) = fast.filter(|&r| r > 0) {
            let dev = Some(fans[cand_idx].device_name.clone());
            *fguard = Some(FanCacheState {
                rpm: Some(rpm),
                device: dev.clone(),
                ts: now,
                active_channel: Some((cand_idx, ch_idx)),
                last_full_scan,
            });
            return (Some(rpm), dev);
        }
    }
    scan_all_fan_channels_and_cache(fans, fguard, now, &mut read)
}

fn scan_all_fan_channels_and_cache(
    fans: &[FanDevicePlan],
    fguard: &mut Option<FanCacheState>,
    now: std::time::Instant,
    read: &mut impl FnMut(&str, &str) -> Option<u32>,
) -> (Option<u32>, Option<String>) {
    let _section = prof::section("power.fan_scan");
    let mut best_prio = 0u8;
    let mut best_rpm: Option<u32> = None;
    let mut best_dev: Option<String> = None;
    let mut best_idx: Option<(usize, usize)> = None;

    for (cand_idx, cand) in fans.iter().enumerate() {
        if cand.priority < best_prio {
            break;
        }
        for (ch_idx, (inp, flt)) in cand.channels.iter().enumerate() {
            if let Some(rpm) = read(inp, flt) {
                let should_replace = cand.priority > best_prio
                    || (cand.priority == best_prio && best_rpm.is_none_or(|prev| rpm > prev));
                if should_replace {
                    best_prio = cand.priority;
                    best_rpm = Some(rpm);
                    best_dev = Some(cand.device_name.clone());
                    best_idx = (rpm > 0).then_some((cand_idx, ch_idx));
                }
            }
        }
    }

    *fguard = Some(FanCacheState {
        rpm: best_rpm,
        device: best_dev.clone(),
        ts: now,
        active_channel: best_idx,
        last_full_scan: now,
    });
    (best_rpm, best_dev)
}

/// Read hardware fan speed and live board power draw from /sys/class/hwmon
pub fn get_hardware_power_fan() -> HardwarePowerFan {
    if crate::file_cache::is_default_sysfs_root() {
        return read_hardware_power_fan_default();
    }
    get_hardware_power_fan_uncached()
}

fn get_hardware_power_fan_uncached() -> HardwarePowerFan {
    get_hardware_power_fan_uncached_opts(true)
}

fn get_hardware_power_fan_uncached_opts(include_fan: bool) -> HardwarePowerFan {
    let mut result = HardwarePowerFan::default();

    let mut best_power_priority = 0u8;
    let mut best_power_uw = 0u32;
    let mut best_fan_priority = 0u8;

    let devices: Vec<(PathBuf, String)> = if crate::file_cache::is_default_sysfs_root() {
        static HWMON_DEVS: std::sync::OnceLock<Vec<(PathBuf, String)>> = std::sync::OnceLock::new();
        HWMON_DEVS.get_or_init(discover_hwmon_devices).clone()
    } else {
        discover_hwmon_devices()
    };

    if !devices.is_empty() {
        let mut fallback_fan_dirs: Vec<(PathBuf, String)> = Vec::new();

        for (path, dev_name) in devices {
            let dev_name_lower = dev_name.to_lowercase();

            // Explicit fan controller matching:
            // emc2305 / emc -> priority 3
            // fan -> priority 2
            // any other device exposing fan[1..]_input -> priority 1 (fallback)
            let fan_priority = if dev_name_lower.contains("emc") {
                3
            } else if dev_name_lower.contains("fan") {
                2
            } else {
                0
            };

            // Power monitor matching:
            // ina232 / ina2 -> priority 2
            // ina / power -> priority 1
            let power_priority =
                if dev_name_lower.contains("ina232") || dev_name_lower.contains("ina2") {
                    2
                } else if dev_name_lower.contains("ina") || dev_name_lower.contains("power") {
                    1
                } else {
                    0
                };

            if fan_priority == 0 && power_priority == 0 {
                // Defer non-fan/non-power hwmon directories (e.g. 44 thermal zones on Ventuno Q)
                // so we never call fs::read_dir on them when a dedicated fan controller is present.
                fallback_fan_dirs.push((path, dev_name));
                continue;
            }

            let effective_fan_prio = if fan_priority > 0 { fan_priority } else { 1 };
            let scan_fan = include_fan && effective_fan_prio >= best_fan_priority;
            let scan_power = power_priority >= best_power_priority && power_priority > 0;

            let readings = scan_hwmon_device_dir(&path, scan_fan, scan_power);

            if let Some(rpm) = readings.fan_rpm {
                let should_replace_fan = effective_fan_prio > best_fan_priority
                    || (effective_fan_prio == best_fan_priority
                        && result.fan_rpm.is_none_or(|current_rpm| rpm > current_rpm));
                if should_replace_fan {
                    best_fan_priority = effective_fan_prio;
                    result.fan_rpm = Some(rpm);
                    result.fan_device = Some(if !dev_name.is_empty() {
                        dev_name.clone()
                    } else {
                        "fan".to_string()
                    });
                }
            }

            if let Some(uw) = readings.power_uw {
                let should_replace_power = power_priority > best_power_priority
                    || (power_priority == best_power_priority
                        && (result.board_power_watts.is_none() || uw > best_power_uw));
                if should_replace_power {
                    best_power_priority = power_priority;
                    best_power_uw = uw;
                    result.board_power_watts = Some(uw as f64 / 1_000_000.0);
                    result.power_device = Some(dev_name);
                    result.board_voltage_v = readings.volt_mv.map(|mv| mv as f64 / 1_000.0);
                    result.board_current_a = readings.curr_ma.map(|ma| ma as f64 / 1_000.0);
                }
            }
        }

        // Only scan deferred generic hwmon directories if no dedicated fan controller (priority >= 2)
        // was found during the primary pass.
        if include_fan && best_fan_priority <= 1 {
            for (path, dev_name) in fallback_fan_dirs {
                let readings = scan_hwmon_device_dir(&path, true, false);
                if let Some(rpm) = readings.fan_rpm {
                    let effective_prio = 1;
                    let should_replace_fan = effective_prio > best_fan_priority
                        || (effective_prio == best_fan_priority
                            && result.fan_rpm.is_none_or(|current_rpm| rpm > current_rpm));
                    if should_replace_fan {
                        best_fan_priority = effective_prio;
                        result.fan_rpm = Some(rpm);
                        result.fan_device = Some(if !dev_name.is_empty() {
                            dev_name
                        } else {
                            "fan".to_string()
                        });
                    }
                }
            }
        }
    }

    let baseline = get_idle_baseline_watts();
    result.idle_baseline_watts = baseline;
    result.power_above_idle_watts = result
        .board_power_watts
        .map(|w| ((w - baseline).max(0.0) * 100.0).round() / 100.0)
        .unwrap_or(0.0);

    result
}

/// Calibrate board idle baseline power by taking `samples` consecutive readings
/// from live hardware power sensors (e.g. INA232) spaced by `interval`.
/// Updates the active idle baseline if successful and returns the calibrated value in Watts.
pub fn calibrate_idle_baseline(samples: usize, interval: std::time::Duration) -> Option<f64> {
    let mut readings = Vec::with_capacity(samples);
    for i in 0..samples {
        if i > 0 && !interval.is_zero() {
            std::thread::sleep(interval);
        }
        let pwr = get_hardware_power_fan_uncached();
        if let Some(w) = pwr.board_power_watts {
            readings.push(w);
        }
    }
    if readings.is_empty() {
        return None;
    }
    let sum: f64 = readings.iter().sum();
    let avg = ((sum / readings.len() as f64) * 100.0).round() / 100.0;
    set_idle_baseline_watts(avg);
    Some(avg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_cache::EnvGuard;

    #[test]
    fn test_dynamic_hwmon_prioritization_and_fan_channels() {
        let temp_dir = std::env::temp_dir().join(format!("ventop_hw_hwmon_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let hwmon0 = temp_dir.join("sys/class/hwmon/hwmon0");
        let hwmon17 = temp_dir.join("sys/class/hwmon/hwmon17");
        let hwmon8 = temp_dir.join("sys/class/hwmon/hwmon8");
        std::fs::create_dir_all(&hwmon0).unwrap();
        std::fs::create_dir_all(&hwmon17).unwrap();
        std::fs::create_dir_all(&hwmon8).unwrap();

        // hwmon0 is generic power device (priority 1)
        std::fs::write(hwmon0.join("name"), "generic_power\n").unwrap();
        std::fs::write(hwmon0.join("power1_input"), "1000000\n").unwrap();

        // hwmon17 is ina232 (priority 2, must override generic_power)
        std::fs::write(hwmon17.join("name"), "ina232\n").unwrap();
        std::fs::write(hwmon17.join("power1_input"), "12400000\n").unwrap();
        std::fs::write(hwmon17.join("in1_input"), "12050\n").unwrap();
        std::fs::write(hwmon17.join("curr1_input"), "1030\n").unwrap();

        // hwmon8 is emc2305 with all 5 channels (fan1_input..fan5_input, only fan3_input active)
        std::fs::write(hwmon8.join("name"), "emc2305\n").unwrap();
        std::fs::write(hwmon8.join("fan1_input"), "0\n").unwrap();
        std::fs::write(hwmon8.join("fan2_input"), "0\n").unwrap();
        std::fs::write(hwmon8.join("fan3_input"), "2850\n").unwrap();
        std::fs::write(hwmon8.join("fan4_input"), "0\n").unwrap();
        std::fs::write(hwmon8.join("fan5_input"), "0\n").unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        let pf = get_hardware_power_fan();
        assert_eq!(pf.board_power_watts, Some(12.4));
        assert_eq!(pf.board_voltage_v, Some(12.05));
        assert_eq!(pf.board_current_a, Some(1.03));
        assert_eq!(pf.power_device.as_deref(), Some("ina232"));
        assert_eq!(pf.fan_rpm, Some(2850));
        assert_eq!(pf.fan_device.as_deref(), Some("emc2305"));

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_ventuno_emc2305_five_channel_all_positions_active() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_hw_emc5ch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let hwmon0 = temp_dir.join("sys/class/hwmon/hwmon0");
        std::fs::create_dir_all(&hwmon0).unwrap();
        std::fs::write(hwmon0.join("name"), "emc2305\n").unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);

        for active_ch in 1..=5 {
            for ch in 1..=5 {
                let rpm = if ch == active_ch { 2818 } else { 0 };
                std::fs::write(
                    hwmon0.join(format!("fan{}_input", ch)),
                    format!("{}\n", rpm),
                )
                .unwrap();
                std::fs::write(hwmon0.join(format!("fan{}_fault", ch)), "0\n").unwrap();
            }
            crate::file_cache::reset_file_cache();

            let pf = get_hardware_power_fan();
            assert_eq!(
                pf.fan_rpm,
                Some(2818),
                "Failed to read 2818 RPM when active channel was fan{}",
                active_ch
            );
            assert_eq!(pf.fan_device.as_deref(), Some("emc2305"));
        }

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_emc2305_ignores_faulted_and_saturated_fan_channels() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_hw_emcfault_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let hwmon0 = temp_dir.join("sys/class/hwmon/hwmon0");
        std::fs::create_dir_all(&hwmon0).unwrap();
        std::fs::write(hwmon0.join("name"), "emc2305\n").unwrap();

        // fan1: valid 2818 RPM, no fault
        std::fs::write(hwmon0.join("fan1_input"), "2818\n").unwrap();
        std::fs::write(hwmon0.join("fan1_fault"), "0\n").unwrap();
        // fan2: bogus 9500 RPM, faulted (fan2_fault = 1)
        std::fs::write(hwmon0.join("fan2_input"), "9500\n").unwrap();
        std::fs::write(hwmon0.join("fan2_fault"), "1\n").unwrap();
        // fan3: saturated 65535 RPM (> MAX_SANE_FAN_RPM), even with fan3_fault = 0
        std::fs::write(hwmon0.join("fan3_input"), "65535\n").unwrap();
        std::fs::write(hwmon0.join("fan3_fault"), "0\n").unwrap();
        // fan4..fan5: unused 0 RPM
        std::fs::write(hwmon0.join("fan4_input"), "0\n").unwrap();
        std::fs::write(hwmon0.join("fan5_input"), "0\n").unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        let pf = get_hardware_power_fan();
        assert_eq!(pf.fan_rpm, Some(2818));
        assert_eq!(pf.fan_device.as_deref(), Some("emc2305"));

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_ina232_shunt_in0_vs_bus_in1_voltage_selection() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_hw_ina232_in0_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let hwmon12 = temp_dir.join("sys/class/hwmon/hwmon12");
        std::fs::create_dir_all(&hwmon12).unwrap();
        std::fs::write(hwmon12.join("name"), "ina232\n").unwrap();
        std::fs::write(hwmon12.join("power1_input"), "12400000\n").unwrap();
        // in0_input is shunt voltage (8 mV), in1_input is 12V bus voltage (12050 mV)
        std::fs::write(hwmon12.join("in0_input"), "8\n").unwrap();
        std::fs::write(hwmon12.join("in1_input"), "12050\n").unwrap();
        std::fs::write(hwmon12.join("curr1_input"), "1030\n").unwrap();
        // Non-numeric / bogus *_input files must be ignored
        std::fs::write(hwmon12.join("in_label_input"), "99999\n").unwrap();
        std::fs::write(hwmon12.join("power_avg_input"), "99999999\n").unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        let pf = get_hardware_power_fan();
        assert_eq!(pf.board_power_watts, Some(12.4));
        assert_eq!(pf.board_voltage_v, Some(12.05));
        assert_eq!(pf.board_current_a, Some(1.03));

        // Verify fallback to in0_input when no in[1..]_input exists
        std::fs::remove_file(hwmon12.join("in1_input")).unwrap();
        crate::file_cache::reset_file_cache();
        let pf_fallback = get_hardware_power_fan();
        assert_eq!(pf_fallback.board_voltage_v, Some(0.008));

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_multi_device_priority_hierarchy_and_no_metric_bleed() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_hw_prio_bleed_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let hwmon0 = temp_dir.join("sys/class/hwmon/hwmon0");
        let hwmon1 = temp_dir.join("sys/class/hwmon/hwmon1");
        let hwmon2 = temp_dir.join("sys/class/hwmon/hwmon2");
        let hwmon3 = temp_dir.join("sys/class/hwmon/hwmon3");
        std::fs::create_dir_all(&hwmon0).unwrap();
        std::fs::create_dir_all(&hwmon1).unwrap();
        std::fs::create_dir_all(&hwmon2).unwrap();
        std::fs::create_dir_all(&hwmon3).unwrap();

        // Generic sensor (fan priority 1, 1500 RPM; power priority 1) vs pwm_fan (fan priority 2, 0 RPM)
        std::fs::write(hwmon0.join("name"), "generic_power\n").unwrap();
        std::fs::write(hwmon0.join("fan1_input"), "1500\n").unwrap();

        std::fs::write(hwmon1.join("name"), "pwm_fan\n").unwrap();
        std::fs::write(hwmon1.join("fan1_input"), "0\n").unwrap();

        // Lower-priority power sensors in both hwmon0 and hwmon3 (so at least one is visited
        // before hwmon2 regardless of read_dir order) with voltage and current attributes
        std::fs::write(hwmon0.join("power1_input"), "5000000\n").unwrap();
        std::fs::write(hwmon0.join("in1_input"), "5000\n").unwrap();
        std::fs::write(hwmon0.join("curr1_input"), "500\n").unwrap();

        std::fs::write(hwmon3.join("name"), "generic_power\n").unwrap();
        std::fs::write(hwmon3.join("power1_input"), "5000000\n").unwrap();
        std::fs::write(hwmon3.join("in1_input"), "5000\n").unwrap();
        std::fs::write(hwmon3.join("curr1_input"), "500\n").unwrap();

        // Higher-priority ina232 in hwmon2 exposing ONLY power1_input (no in*_input or curr*_input)
        std::fs::write(hwmon2.join("name"), "ina232\n").unwrap();
        std::fs::write(hwmon2.join("power1_input"), "11800000\n").unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        let pf = get_hardware_power_fan();

        // pwm_fan (priority 2) must beat generic_dev (priority 1) even at 0 RPM
        assert_eq!(pf.fan_device.as_deref(), Some("pwm_fan"));
        assert_eq!(pf.fan_rpm, Some(0));

        // ina232 (priority 2) must win and clear stale voltage/current from lower-priority sensors
        assert_eq!(pf.power_device.as_deref(), Some("ina232"));
        assert_eq!(pf.board_power_watts, Some(11.8));
        assert_eq!(pf.board_voltage_v, None);
        assert_eq!(pf.board_current_a, None);

        // Adding emc2305 (priority 3) must beat pwm_fan (priority 2)
        std::fs::write(hwmon3.join("name"), "emc2305\n").unwrap();
        std::fs::write(hwmon3.join("fan1_input"), "2400\n").unwrap();
        crate::file_cache::reset_file_cache();

        let pf2 = get_hardware_power_fan();
        assert_eq!(pf2.fan_device.as_deref(), Some("emc2305"));
        assert_eq!(pf2.fan_rpm, Some(2400));

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_calibrate_idle_baseline() {
        let temp_dir = std::env::temp_dir().join(format!("ventop_hw_calib_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let hwmon0 = temp_dir.join("sys/class/hwmon/hwmon0");
        std::fs::create_dir_all(&hwmon0).unwrap();
        std::fs::write(hwmon0.join("name"), "ina232\n").unwrap();
        std::fs::write(hwmon0.join("power1_input"), "10500000\n").unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        let calibrated = calibrate_idle_baseline(2, std::time::Duration::from_millis(1));
        assert_eq!(calibrated, Some(10.5));
        assert_eq!(get_idle_baseline_watts(), 10.5);

        // Reset to default
        set_idle_baseline_watts(11.3);

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_fallback_generic_fan_and_thermal_hwmon_skip() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_hw_thermal_skip_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);

        // Create 44 thermal hwmon directories alongside emc2305 (hwmon0) and ina232 (hwmon4)
        for i in 0..46 {
            let dir = temp_dir.join(format!("sys/class/hwmon/hwmon{}", i));
            std::fs::create_dir_all(&dir).unwrap();
            if i == 0 {
                std::fs::write(dir.join("name"), "emc2305\n").unwrap();
                std::fs::write(dir.join("fan1_input"), "2818\n").unwrap();
                std::fs::write(dir.join("fan1_fault"), "0\n").unwrap();
            } else if i == 4 {
                std::fs::write(dir.join("name"), "ina232\n").unwrap();
                std::fs::write(dir.join("power1_input"), "11500000\n").unwrap();
                std::fs::write(dir.join("in1_input"), "12000\n").unwrap();
                std::fs::write(dir.join("curr1_input"), "958\n").unwrap();
            } else {
                std::fs::write(dir.join("name"), format!("tsens_tz_sensor{}\n", i)).unwrap();
                std::fs::write(dir.join("temp1_input"), "45000\n").unwrap();
            }
        }

        let _guard = EnvGuard::set_root(&temp_dir);
        let pf = get_hardware_power_fan();
        assert_eq!(pf.fan_rpm, Some(2818));
        assert_eq!(pf.fan_device.as_deref(), Some("emc2305"));
        assert_eq!(pf.board_power_watts, Some(11.5));
        assert_eq!(pf.power_device.as_deref(), Some("ina232"));

        // Verify fallback pass discovers generic fan device when no emc/fan device is present
        std::fs::write(
            temp_dir.join("sys/class/hwmon/hwmon0/name"),
            "some_custom_asic\n",
        )
        .unwrap();
        std::fs::write(temp_dir.join("sys/class/hwmon/hwmon0/fan1_input"), "1800\n").unwrap();
        crate::file_cache::reset_file_cache();

        let pf_fallback = get_hardware_power_fan();
        assert_eq!(pf_fallback.fan_rpm, Some(1800));
        assert_eq!(pf_fallback.fan_device.as_deref(), Some("some_custom_asic"));

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_fan_channel_failover_helper() {
        let temp_dir =
            std::env::temp_dir().join(format!("ventop_hw_fan_failover_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let hwmon0 = temp_dir.join("sys/class/hwmon/hwmon0");
        std::fs::create_dir_all(&hwmon0).unwrap();
        std::fs::write(hwmon0.join("name"), "emc2305\n").unwrap();
        std::fs::write(hwmon0.join("fan1_input"), "2500\n").unwrap();
        std::fs::write(hwmon0.join("fan1_fault"), "0\n").unwrap();
        std::fs::write(hwmon0.join("fan3_input"), "0\n").unwrap();
        std::fs::write(hwmon0.join("fan3_fault"), "0\n").unwrap();

        let _guard = EnvGuard::set_root(&temp_dir);
        let plan = StaticHwmonPlan {
            fan_candidates: vec![FanDevicePlan {
                priority: 3,
                device_name: "emc2305".to_string(),
                channels: vec![
                    (
                        hwmon0.join("fan1_input").to_string_lossy().to_string(),
                        hwmon0.join("fan1_fault").to_string_lossy().to_string(),
                    ),
                    (
                        hwmon0.join("fan3_input").to_string_lossy().to_string(),
                        hwmon0.join("fan3_fault").to_string_lossy().to_string(),
                    ),
                ],
            }],
            power_candidates: Vec::new(),
        };
        let mut fguard = None;
        let now = std::time::Instant::now();
        let (rpm1, dev1) = scan_all_fan_channels_and_cache(
            &plan.fan_candidates,
            &mut fguard,
            now,
            &mut read_fan_channel,
        );
        assert_eq!(rpm1, Some(2500));
        assert_eq!(dev1.as_deref(), Some("emc2305"));
        assert_eq!(fguard.as_ref().unwrap().active_channel, Some((0, 0)));

        // Simulate fan1 dropping to 0 and fan3 spinning up
        std::fs::write(hwmon0.join("fan1_input"), "0\n").unwrap();
        std::fs::write(hwmon0.join("fan3_input"), "3100\n").unwrap();
        crate::file_cache::reset_file_cache();

        assert!(read_fan_channel(
            &plan.fan_candidates[0].channels[0].0,
            &plan.fan_candidates[0].channels[0].1
        )
        .filter(|&r| r > 0)
        .is_none());
        let (rpm2, _) = scan_all_fan_channels_and_cache(
            &plan.fan_candidates,
            &mut fguard,
            now,
            &mut read_fan_channel,
        );
        assert_eq!(rpm2, Some(3100));
        assert_eq!(fguard.as_ref().unwrap().active_channel, Some((0, 1)));

        drop(_guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_vi_power_rounded_to_1_mw() {
        // 12000 mV x 766 mA = 9 192 000 uW: exact
        assert_eq!(vi_power_mw(12000, 766), 9192);
        assert_eq!(
            f64::from(vi_power_mw(12000, 766) * 1000) / 1_000_000.0,
            9.192
        );
        // 12001 mV x 500 mA = 6 000 500 uW: half a mW rounds up
        assert_eq!(vi_power_mw(12001, 500), 6001);
        // 12001 mV x 499 mA = 5 988 499 uW: below half rounds down
        assert_eq!(vi_power_mw(12001, 499), 5988);
        // 12049 mV x 755 mA = 9 096 995 uW: 9.097 W, no uW digits
        assert_eq!(vi_power_mw(12049, 755), 9097);
        assert_eq!(
            f64::from(vi_power_mw(12049, 755) * 1000) / 1_000_000.0,
            9.097
        );
        assert_eq!(vi_power_mw(0, 0), 0);
        assert_eq!(vi_power_mw(u32::MAX, u32::MAX), u32::MAX);
    }

    /// X26-a: with every channel at 0 RPM no channel is read between the 15 s full scans; a fan
    /// that starts is reported at the next full scan; a spinning fan keeps the 3 s single-channel
    /// read, and a stop of that fan is seen at its next read.
    #[test]
    fn test_stopped_fan_read_only_on_full_scan() {
        let fans = vec![FanDevicePlan {
            priority: 3,
            device_name: "emc2305".to_string(),
            channels: (0..5).map(|i| (i.to_string(), format!("f{i}"))).collect(),
        }];
        let t0 = std::time::Instant::now();
        let mut state = None;
        let mut rpm = [0u32; 5];
        let mut reads = Vec::new(); // (second, channel)
                                    // One collect per second, as `--stream 1000`.
        let collect = |sec: u64,
                       rpm: &[u32; 5],
                       state: &mut Option<FanCacheState>,
                       reads: &mut Vec<(u64, usize)>| {
            let now = t0 + std::time::Duration::from_secs(sec);
            refresh_fan_state(&fans, state, now, |inp, _| {
                let ch: usize = inp.parse().unwrap();
                reads.push((sec, ch));
                Some(rpm[ch])
            })
            .0
        };

        // Stopped fan: one full scan at 0 s, then no reads until 15 s.
        for sec in 0..4 {
            assert_eq!(collect(sec, &rpm, &mut state, &mut reads), Some(0));
        }
        // The fan starts at 4 s: still reported stopped until the full scan at 15 s.
        rpm[0] = 2500;
        for sec in 4..15 {
            assert_eq!(
                collect(sec, &rpm, &mut state, &mut reads),
                Some(0),
                "at {sec} s"
            );
        }
        assert_eq!(reads.len(), 5);
        assert!(reads.iter().all(|&(sec, _)| sec == 0));
        assert_eq!(collect(15, &rpm, &mut state, &mut reads), Some(2500));
        assert_eq!(reads.len(), 10);
        assert_eq!(state.as_ref().unwrap().active_channel, Some((0, 0)));

        // Spinning fan: only channel 0, every 3 s (18, 21, 24, 27), full scan again at 30 s.
        reads.clear();
        for sec in 16..30 {
            rpm[0] = 2500 + sec as u32;
            assert!(collect(sec, &rpm, &mut state, &mut reads).is_some_and(|r| r > 0));
        }
        assert_eq!(reads, vec![(18, 0), (21, 0), (24, 0), (27, 0)]);
        reads.clear();
        assert_eq!(collect(30, &rpm, &mut state, &mut reads), Some(2529));
        assert_eq!(reads.len(), 5);

        // The fan stops at 31 s: the fast read at 33 s sees 0 and scans all channels at once;
        // then nothing is read until the full scan at 48 s.
        rpm[0] = 0;
        reads.clear();
        for sec in 31..48 {
            let expect = if sec < 33 { Some(2529) } else { Some(0) };
            assert_eq!(
                collect(sec, &rpm, &mut state, &mut reads),
                expect,
                "at {sec} s"
            );
        }
        assert_eq!(reads.len(), 6);
        assert!(reads.iter().all(|&(sec, _)| sec == 33));
        assert_eq!(collect(48, &rpm, &mut state, &mut reads), Some(0));
        assert_eq!(reads.len(), 11);
    }
}
