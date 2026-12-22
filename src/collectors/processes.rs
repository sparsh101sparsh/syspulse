use std::cmp::Ordering;

use serde::{Deserialize, Serialize};
use sysinfo::{Pid, ProcessStatus, Signal, System};

use crate::errors::ProcessActionError;

use super::{ProcessEntry, ProcessStatusKind};

/// Columns supported for process table sorting.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ProcessSortColumn {
    Cpu,
    Memory,
    Name,
    Pid,
    Disk,
}

impl ProcessSortColumn {
    pub fn next(self) -> Self {
        match self {
            Self::Cpu => Self::Memory,
            Self::Memory => Self::Name,
            Self::Name => Self::Pid,
            Self::Pid => Self::Disk,
            Self::Disk => Self::Cpu,
        }
    }

    pub fn default_order(self) -> SortOrder {
        match self {
            Self::Cpu | Self::Memory | Self::Disk => SortOrder::Descending,
            Self::Name | Self::Pid => SortOrder::Ascending,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
            Self::Name => "Name",
            Self::Pid => "PID",
            Self::Disk => "Disk I/O",
        }
    }
}

/// Sort direction for process tables.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SortOrder {
    Ascending,
    Descending,
}

impl SortOrder {
    pub fn toggle(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }

    pub fn arrow(self) -> &'static str {
        match self {
            Self::Ascending => "▲",
            Self::Descending => "▼",
        }
    }
}

/// Status filter applied to the process list.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ProcessStatusFilter {
    All,
    Running,
    Sleeping,
    Idle,
    Stopped,
    Zombie,
}

impl ProcessStatusFilter {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Running,
            Self::Running => Self::Sleeping,
            Self::Sleeping => Self::Idle,
            Self::Idle => Self::Stopped,
            Self::Stopped => Self::Zombie,
            Self::Zombie => Self::All,
        }
    }

    pub fn matches(self, status: ProcessStatusKind) -> bool {
        match self {
            Self::All => true,
            Self::Running => status == ProcessStatusKind::Running,
            Self::Sleeping => status == ProcessStatusKind::Sleeping,
            Self::Idle => status == ProcessStatusKind::Idle,
            Self::Stopped => status == ProcessStatusKind::Stopped,
            Self::Zombie => status == ProcessStatusKind::Zombie,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Running => "Running",
            Self::Sleeping => "Sleeping",
            Self::Idle => "Idle",
            Self::Stopped => "Stopped",
            Self::Zombie => "Zombie",
        }
    }
}

/// Collects running processes from `sysinfo::System` without exposing CLI arguments or env vars.
pub fn collect_processes(system: &System, _max_processes: usize) -> (Vec<ProcessEntry>, usize) {
    let raw_processes = system.processes();
    let total_count = raw_processes.len();
    let mut entries = Vec::with_capacity(total_count);

    for (pid, process) in raw_processes {
        let name = process.name().to_string_lossy().into_owned();
        let exe_path = process
            .exe()
            .and_then(|p| p.to_str().map(|s| s.to_string()))
            .filter(|s| !s.is_empty());

        let disk = process.disk_usage();
        let has_disk_counters = disk.total_read_bytes > 0
            || disk.total_written_bytes > 0
            || disk.read_bytes > 0
            || disk.written_bytes > 0;

        let cpu_raw = process.cpu_usage() as f64;
        let cpu_usage_percent = if cpu_raw.is_finite() && cpu_raw >= 0.0 {
            cpu_raw
        } else {
            0.0
        };

        entries.push(ProcessEntry {
            pid: pid.as_u32(),
            name,
            exe_path,
            cpu_usage_percent,
            memory_bytes: process.memory(),
            virtual_memory_bytes: process.virtual_memory(),
            disk_read_bytes: has_disk_counters.then_some(disk.read_bytes),
            disk_written_bytes: has_disk_counters.then_some(disk.written_bytes),
            total_disk_read_bytes: has_disk_counters.then_some(disk.total_read_bytes),
            total_disk_written_bytes: has_disk_counters.then_some(disk.total_written_bytes),
            status: map_status(process.status()),
            start_time_epoch: process.start_time(),
            run_time_seconds: process.run_time(),
            parent_pid: process.parent().map(|p| p.as_u32()),
            thread_count: process.tasks().map(|t| t.len()),
        });
    }

    (entries, total_count)
}

/// Filters and sorts process references without cloning `ProcessEntry` structs.
pub fn filter_and_sort_processes<'a>(
    processes: &'a [ProcessEntry],
    search_query: &str,
    status_filter: ProcessStatusFilter,
    sort_col: ProcessSortColumn,
    sort_order: SortOrder,
    limit: usize,
) -> Vec<&'a ProcessEntry> {
    let query = search_query.trim().to_ascii_lowercase();

    let mut filtered: Vec<&'a ProcessEntry> = processes
        .iter()
        .filter(|proc_entry| {
            if !status_filter.matches(proc_entry.status) {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            let name_matches = proc_entry.name.to_ascii_lowercase().contains(&query);
            let pid_matches = proc_entry.pid.to_string().contains(&query);
            name_matches || pid_matches
        })
        .collect();

    filtered.sort_by(|a, b| compare_processes(a, b, sort_col, sort_order));
    if filtered.len() > limit {
        filtered.truncate(limit);
    }
    filtered
}

fn compare_processes(
    a: &ProcessEntry,
    b: &ProcessEntry,
    col: ProcessSortColumn,
    order: SortOrder,
) -> Ordering {
    let base = match col {
        ProcessSortColumn::Cpu => a
            .cpu_usage_percent
            .partial_cmp(&b.cpu_usage_percent)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.memory_bytes.cmp(&b.memory_bytes))
            .then_with(|| a.pid.cmp(&b.pid)),
        ProcessSortColumn::Memory => a
            .memory_bytes
            .cmp(&b.memory_bytes)
            .then_with(|| {
                a.cpu_usage_percent
                    .partial_cmp(&b.cpu_usage_percent)
                    .unwrap_or(Ordering::Equal)
            })
            .then_with(|| a.pid.cmp(&b.pid)),
        ProcessSortColumn::Name => a
            .name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.pid.cmp(&b.pid)),
        ProcessSortColumn::Pid => a.pid.cmp(&b.pid),
        ProcessSortColumn::Disk => {
            let a_io = disk_activity_bytes(a);
            let b_io = disk_activity_bytes(b);
            a_io.cmp(&b_io)
                .then_with(|| a.memory_bytes.cmp(&b.memory_bytes))
                .then_with(|| a.pid.cmp(&b.pid))
        }
    };

    match order {
        SortOrder::Ascending => base,
        SortOrder::Descending => base.reverse(),
    }
}

/// Combined recent + cumulative disk activity used when sorting by disk I/O.
pub fn disk_activity_bytes(entry: &ProcessEntry) -> u64 {
    let recent = entry
        .disk_read_bytes
        .unwrap_or(0)
        .saturating_add(entry.disk_written_bytes.unwrap_or(0));
    if recent > 0 {
        recent
    } else {
        entry
            .total_disk_read_bytes
            .unwrap_or(0)
            .saturating_add(entry.total_disk_written_bytes.unwrap_or(0))
    }
}

/// Sends `SIGTERM` to the given PID without attempting to escalate or bypass OS permissions.
pub fn terminate_process(system: &mut System, pid: u32) -> Result<(), ProcessActionError> {
    let sys_pid = Pid::from_u32(pid);
    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[sys_pid]), true);

    let process = system
        .process(sys_pid)
        .ok_or(ProcessActionError::NotFound { pid })?;

    match process.kill_with(Signal::Term) {
        Some(true) => Ok(()),
        Some(false) => Err(ProcessActionError::PermissionDenied { pid }),
        None => Err(ProcessActionError::SignalFailed {
            pid,
            reason: "SIGTERM is not supported on this platform".to_string(),
        }),
    }
}

fn map_status(status: ProcessStatus) -> ProcessStatusKind {
    match status {
        ProcessStatus::Run => ProcessStatusKind::Running,
        ProcessStatus::Sleep | ProcessStatus::UninterruptibleDiskSleep => {
            ProcessStatusKind::Sleeping
        }
        ProcessStatus::Idle => ProcessStatusKind::Idle,
        ProcessStatus::Stop | ProcessStatus::Tracing | ProcessStatus::Parked | ProcessStatus::LockBlocked => {
            ProcessStatusKind::Stopped
        }
        ProcessStatus::Zombie => ProcessStatusKind::Zombie,
        ProcessStatus::Dead | ProcessStatus::Wakekill | ProcessStatus::Waking => {
            ProcessStatusKind::Dead
        }
        ProcessStatus::Unknown(_) => ProcessStatusKind::Unknown,
    }
}
