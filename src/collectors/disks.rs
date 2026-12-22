use std::collections::HashSet;

use sysinfo::{DiskKind, Disks};

use super::memory::compute_ratio_percent;
use super::{DiskKindSummary, DiskMetrics};

/// Collects mounted disk volumes and capacity statistics.
pub fn collect_disks(disks: &Disks) -> Vec<DiskMetrics> {
    let mut result: Vec<DiskMetrics> = disks
        .list()
        .iter()
        .map(|disk| {
            let mount_point = disk.mount_point().to_string_lossy().into_owned();
            let raw_name = disk.name().to_string_lossy().trim().to_string();
            let name = if raw_name.is_empty() {
                mount_point.clone()
            } else {
                raw_name
            };
            let fs_raw = disk.file_system().to_string_lossy().trim().to_string();
            let file_system = (!fs_raw.is_empty()).then_some(fs_raw);
            let total_bytes = disk.total_space();
            let available_bytes = disk.available_space().min(total_bytes);
            let used_bytes = total_bytes.saturating_sub(available_bytes);
            let usage_percent = compute_ratio_percent(used_bytes, total_bytes);
            let kind = match disk.kind() {
                DiskKind::SSD => DiskKindSummary::Ssd,
                DiskKind::HDD => DiskKindSummary::Hdd,
                DiskKind::Unknown(_) => DiskKindSummary::Unknown,
            };

            DiskMetrics {
                name,
                mount_point,
                file_system,
                kind,
                total_bytes,
                used_bytes,
                available_bytes,
                usage_percent,
                is_removable: disk.is_removable(),
                is_read_only: disk.is_read_only(),
            }
        })
        .collect();

    result.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
    result
}

/// Estimates aggregate storage usage without double-counting APFS/subvolume mounts
/// that share identical capacity and available space (common on macOS `/`, `/System/Volumes/Data`).
pub fn aggregate_disk_usage_percent(disks: &[DiskMetrics]) -> f64 {
    if disks.is_empty() {
        return 0.0;
    }

    // Prefer root volume if present, deduplicating identical total+available pairs across volumes.
    let mut seen_containers: HashSet<(u64, u64)> = HashSet::new();
    let mut total_sum = 0_u64;
    let mut used_sum = 0_u64;

    for disk in disks {
        if disk.total_bytes == 0 || disk.is_read_only {
            continue;
        }
        let key = (disk.total_bytes, disk.available_bytes);
        if seen_containers.insert(key) {
            total_sum = total_sum.saturating_add(disk.total_bytes);
            used_sum = used_sum.saturating_add(disk.used_bytes);
        }
    }

    if total_sum == 0 {
        // Fall back to counting all non-zero disks if everything was read-only.
        for disk in disks {
            if disk.total_bytes > 0 && seen_containers.insert((disk.total_bytes, disk.available_bytes))
            {
                total_sum = total_sum.saturating_add(disk.total_bytes);
                used_sum = used_sum.saturating_add(disk.used_bytes);
            }
        }
    }

    compute_ratio_percent(used_sum, total_sum)
}
