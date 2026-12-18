// SPDX-License-Identifier: BSD-3-Clause AND MIT
// Portions Copyright (c) 2025 Alex Jokela and contributors (BSD-3-Clause)
// Portions Copyright (c) 2026 Piotr Błażejewicz and contributors (MIT)

pub mod action_brain;
pub mod diagnostics;
/// Cached sysfs/procfs reads: shared with the other edge monitors.
pub use edgetop_core::file_cache;
pub mod hardware;
pub mod hexagon;
pub mod platform;
pub mod proc_scan;
pub mod snapshot;
pub mod sysinfo_ext;
#[cfg(test)]
mod test_support;
pub mod tick_cache;
pub mod ui;
