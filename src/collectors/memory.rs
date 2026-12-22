use sysinfo::System;

use super::MemoryMetrics;

/// Collects RAM and swap utilization metrics while preserving OS distinctions
/// between `used`, `available`, and `free` memory.
pub fn collect_memory(system: &System) -> MemoryMetrics {
    let total_bytes = system.total_memory();
    let used_bytes = system.used_memory();
    let raw_available = system.available_memory();
    let raw_free = system.free_memory();

    // If a platform leaves both free and available at 0 despite having RAM, treat free as unsupported.
    let free_bytes = if raw_free == 0 && raw_available == 0 && total_bytes > 0 {
        None
    } else {
        Some(raw_free)
    };

    let available_bytes = reconcile_available_memory(total_bytes, used_bytes, raw_available, raw_free);

    let usage_percent = compute_ratio_percent(used_bytes, total_bytes);

    let swap_total_bytes = system.total_swap();
    let swap_used_bytes = system.used_swap();
    let swap_available_bytes = swap_total_bytes.saturating_sub(swap_used_bytes);
    let swap_usage_percent = compute_ratio_percent(swap_used_bytes, swap_total_bytes);

    MemoryMetrics {
        total_bytes,
        used_bytes,
        available_bytes,
        free_bytes,
        usage_percent,
        swap_total_bytes,
        swap_used_bytes,
        swap_available_bytes,
        swap_usage_percent,
    }
}

/// Guards against OS/library underflows (such as macOS heavy memory compression causing
/// `sysinfo::available_memory()` to clamp to 0 even when `free_memory > 0`).
pub fn reconcile_available_memory(
    total_bytes: u64,
    used_bytes: u64,
    raw_available: u64,
    raw_free: u64,
) -> u64 {
    if raw_available >= raw_free && (raw_available > 0 || raw_free == 0) {
        raw_available.min(total_bytes)
    } else {
        total_bytes
            .saturating_sub(used_bytes)
            .max(raw_free)
            .min(total_bytes)
    }
}

/// Computes `part / total * 100.0` clamped to `[0.0, 100.0]`, returning `0.0` when `total == 0`.
pub fn compute_ratio_percent(part: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    ((part as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
}
