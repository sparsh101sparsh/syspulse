pub mod cpu;
pub mod disks;
pub mod memory;
pub mod network;
pub mod processes;

use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sysinfo::{
    Components, CpuRefreshKind, Disks, MemoryRefreshKind, Networks, ProcessRefreshKind,
    ProcessesToUpdate, RefreshKind, System, MINIMUM_CPU_UPDATE_INTERVAL,
};

use self::network::NetworkTracker;

/// Static and slowly changing metadata about the host machine.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostInfo {
    pub hostname: String,
    pub os_name: String,
    pub os_version: String,
    pub kernel_version: String,
    pub architecture: String,
    pub uptime_seconds: u64,
    pub cpu_brand: String,
    pub physical_cores: Option<usize>,
    pub logical_cores: usize,
}

/// Utilization and frequency metrics for a single logical CPU core.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CoreMetric {
    pub name: String,
    pub usage_percent: f64,
    pub frequency_mhz: Option<u64>,
}

/// System-wide CPU metrics for a single snapshot.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CpuMetrics {
    pub overall_usage_percent: f64,
    pub cores: Vec<CoreMetric>,
    pub frequency_mhz: Option<u64>,
    pub temperature_celsius: Option<f32>,
    pub load_avg_1m: f64,
    pub load_avg_5m: f64,
    pub load_avg_15m: f64,
}

/// System RAM and swap metrics for a single snapshot.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MemoryMetrics {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub free_bytes: Option<u64>,
    pub usage_percent: f64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_available_bytes: u64,
    pub swap_usage_percent: f64,
}

/// Storage device kind reported by the OS.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum DiskKindSummary {
    Ssd,
    Hdd,
    Unknown,
}

impl std::fmt::Display for DiskKindSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ssd => write!(f, "SSD"),
            Self::Hdd => write!(f, "HDD"),
            Self::Unknown => write!(f, "Unknown"),
        }
    }
}

/// Capacity and mount metadata for a mounted volume.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DiskMetrics {
    pub name: String,
    pub mount_point: String,
    pub file_system: Option<String>,
    pub kind: DiskKindSummary,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub usage_percent: f64,
    pub is_removable: bool,
    pub is_read_only: bool,
}

/// Counters and calculated transfer rates for a single network interface.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NetworkMetrics {
    pub interface_name: String,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
    pub total_rx_packets: u64,
    pub total_tx_packets: u64,
    pub total_rx_errors: u64,
    pub total_tx_errors: u64,
    pub rx_bytes_per_sec: f64,
    pub tx_bytes_per_sec: f64,
    pub is_loopback: bool,
    pub mtu: Option<u64>,
}

/// Portable representation of process execution status.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ProcessStatusKind {
    Running,
    Sleeping,
    Idle,
    Stopped,
    Zombie,
    Dead,
    Unknown,
}

impl std::fmt::Display for ProcessStatusKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            Self::Running => "Running",
            Self::Sleeping => "Sleeping",
            Self::Idle => "Idle",
            Self::Stopped => "Stopped",
            Self::Zombie => "Zombie",
            Self::Dead => "Dead",
            Self::Unknown => "Unknown",
        };
        write!(f, "{label}")
    }
}

/// Collected metadata and resource utilization for a single running process.
/// Deliberately omits command-line arguments and environment variables.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProcessEntry {
    pub pid: u32,
    pub name: String,
    pub exe_path: Option<String>,
    pub cpu_usage_percent: f64,
    pub memory_bytes: u64,
    pub virtual_memory_bytes: u64,
    pub disk_read_bytes: Option<u64>,
    pub disk_written_bytes: Option<u64>,
    pub total_disk_read_bytes: Option<u64>,
    pub total_disk_written_bytes: Option<u64>,
    pub status: ProcessStatusKind,
    pub start_time_epoch: u64,
    pub run_time_seconds: u64,
    pub parent_pid: Option<u32>,
    pub thread_count: Option<usize>,
}

/// Complete system snapshot gathered in a single collection pass.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SystemSnapshot {
    pub collected_at: DateTime<Utc>,
    pub host: HostInfo,
    pub cpu: CpuMetrics,
    pub memory: MemoryMetrics,
    pub disks: Vec<DiskMetrics>,
    pub networks: Vec<NetworkMetrics>,
    pub processes: Vec<ProcessEntry>,
    pub total_process_count: usize,
    pub total_rx_bytes_per_sec: f64,
    pub total_tx_bytes_per_sec: f64,
}

/// Stateful collector wrapping `sysinfo` handles and rate trackers.
pub struct SystemCollector {
    system: System,
    disks: Disks,
    networks: Networks,
    components: Components,
    network_tracker: NetworkTracker,
    warmed_up: bool,
    last_cpu_refresh: Instant,
}

impl SystemCollector {
    /// Creates a new collector and performs the initial baseline refresh.
    /// Does not sleep on construction; call `warmup()` before taking the first CPU-accurate snapshot.
    pub fn new() -> Self {
        let refresh_kind = RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::everything())
            .with_memory(MemoryRefreshKind::everything())
            .with_processes(process_refresh_kind());

        let mut system = System::new_with_specifics(refresh_kind);
        system.refresh_specifics(refresh_kind);

        let disks = Disks::new_with_refreshed_list();
        let networks = Networks::new_with_refreshed_list();
        let components = Components::new_with_refreshed_list();

        let now = Instant::now();
        let mut network_tracker = NetworkTracker::default();
        // Establish initial byte baselines so the next tick computes a clean delta rate.
        let _ = network_tracker.collect(&networks, now);

        Self {
            system,
            disks,
            networks,
            components,
            network_tracker,
            warmed_up: false,
            last_cpu_refresh: now,
        }
    }

    /// Waits for `MINIMUM_CPU_UPDATE_INTERVAL` if needed so CPU and network deltas are valid.
    pub fn ensure_warmup(&mut self) {
        if self.warmed_up {
            return;
        }
        let min_wait = MINIMUM_CPU_UPDATE_INTERVAL.saturating_add(Duration::from_millis(25));
        let elapsed = self.last_cpu_refresh.elapsed();
        if elapsed < min_wait {
            std::thread::sleep(min_wait - elapsed);
        }
        self.warmed_up = true;
    }

    /// Performs a full metric refresh and returns a consistent `SystemSnapshot`.
    pub fn collect_snapshot(&mut self, max_processes: usize) -> SystemSnapshot {
        if !self.warmed_up && self.last_cpu_refresh.elapsed() >= MINIMUM_CPU_UPDATE_INTERVAL {
            self.warmed_up = true;
        }

        self.system
            .refresh_cpu_specifics(CpuRefreshKind::everything());
        self.system
            .refresh_memory_specifics(MemoryRefreshKind::everything());
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh_kind());

        self.disks.refresh(true);
        self.networks.refresh(true);
        self.components.refresh(true);

        let now_instant = Instant::now();
        self.last_cpu_refresh = now_instant;

        let cpu_metrics = cpu::collect_cpu(&self.system, &self.components);
        let memory_metrics = memory::collect_memory(&self.system);
        let disk_metrics = disks::collect_disks(&self.disks);
        let network_metrics = self.network_tracker.collect(&self.networks, now_instant);
        let (total_rx_bps, total_tx_bps) = network::aggregate_rates(&network_metrics);
        let (processes, total_process_count) =
            processes::collect_processes(&self.system, max_processes);

        let host = collect_host_info(&self.system);

        SystemSnapshot {
            collected_at: Utc::now(),
            host,
            cpu: cpu_metrics,
            memory: memory_metrics,
            disks: disk_metrics,
            networks: network_metrics,
            processes,
            total_process_count,
            total_rx_bytes_per_sec: total_rx_bps,
            total_tx_bytes_per_sec: total_tx_bps,
        }
    }

    /// Attempts to send SIGTERM to a running process via `sysinfo` without bypassing OS checks.
    pub fn terminate_process(&mut self, pid: u32) -> Result<(), crate::errors::ProcessActionError> {
        processes::terminate_process(&mut self.system, pid)
    }
}

impl Default for SystemCollector {
    fn default() -> Self {
        Self::new()
    }
}

fn process_refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .with_disk_usage()
        .with_exe(sysinfo::UpdateKind::OnlyIfNotSet)
}

fn collect_host_info(system: &System) -> HostInfo {
    let cpu_brand = system
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown".to_string());

    HostInfo {
        hostname: System::host_name().unwrap_or_else(|| "Unknown".to_string()),
        os_name: System::name().unwrap_or_else(|| std::env::consts::OS.to_string()),
        os_version: System::os_version().unwrap_or_else(|| "Unknown".to_string()),
        kernel_version: System::kernel_version().unwrap_or_else(|| "Unknown".to_string()),
        architecture: System::cpu_arch(),
        uptime_seconds: System::uptime(),
        cpu_brand,
        physical_cores: system.physical_core_count(),
        logical_cores: system.cpus().len(),
    }
}

/// Converts bytes/sec into megabits per second (Mbps, base 10^6 bits/s).
pub fn bytes_per_sec_to_mbps(bytes_per_sec: f64) -> f64 {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return 0.0;
    }
    (bytes_per_sec * 8.0) / 1_000_000.0
}

/// Formats byte quantities using IEC/decimal friendly readable units.
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;

    let b = bytes as f64;
    if b >= TIB {
        format!("{:.2} TB", b / TIB)
    } else if b >= GIB {
        format!("{:.1} GB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Formats transfer speeds in human-readable bytes per second.
pub fn format_rate(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return "0 B/s".to_string();
    }
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;

    if bytes_per_sec >= GIB {
        format!("{:.2} GB/s", bytes_per_sec / GIB)
    } else if bytes_per_sec >= MIB {
        format!("{:.1} MB/s", bytes_per_sec / MIB)
    } else if bytes_per_sec >= KIB {
        format!("{:.1} KB/s", bytes_per_sec / KIB)
    } else {
        format!("{:.0} B/s", bytes_per_sec)
    }
}

/// Formats uptime or process duration into `Xd Xh Xm` or `Xh Xm Xs`.
pub fn format_duration(total_seconds: u64) -> String {
    let days = total_seconds / 86_400;
    let hours = (total_seconds % 86_400) / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let seconds = total_seconds % 60;

    if days > 0 {
        format!("{days}d {hours:02}h {minutes:02}m")
    } else if hours > 0 {
        format!("{hours:02}h {minutes:02}m {seconds:02}s")
    } else {
        format!("{minutes:02}m {seconds:02}s")
    }
}
