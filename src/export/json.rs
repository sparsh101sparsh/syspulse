use std::fs;
use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::alerts::{ActiveAlert, AlertHistoryEntry};
use crate::collectors::processes::{
    filter_and_sort_processes, ProcessSortColumn, ProcessStatusFilter, SortOrder,
};
use crate::collectors::{
    CpuMetrics, DiskMetrics, HostInfo, MemoryMetrics, NetworkMetrics, ProcessStatusKind,
    SystemSnapshot,
};
use crate::errors::ExportError;

/// Redacted process summary included in exported reports (omits command-line args/env).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProcessReportEntry {
    pub pid: u32,
    pub name: String,
    pub exe_path: Option<String>,
    pub cpu_usage_percent: f64,
    pub memory_bytes: u64,
    pub status: ProcessStatusKind,
    pub parent_pid: Option<u32>,
    pub start_time_epoch: u64,
    pub disk_read_bytes: Option<u64>,
    pub disk_written_bytes: Option<u64>,
    pub thread_count: Option<usize>,
}

/// Complete serializable system diagnostic report.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SystemReport {
    pub tool: String,
    pub version: String,
    pub collected_at: DateTime<Utc>,
    pub host: HostInfo,
    pub cpu: CpuMetrics,
    pub memory: MemoryMetrics,
    pub disks: Vec<DiskMetrics>,
    pub networks: Vec<NetworkMetrics>,
    pub total_rx_bytes_per_sec: f64,
    pub total_tx_bytes_per_sec: f64,
    pub total_process_count: usize,
    pub processes: Vec<ProcessReportEntry>,
    pub active_alerts: Vec<ActiveAlert>,
    pub recent_alert_history: Vec<AlertHistoryEntry>,
}

pub fn build_report(
    snapshot: &SystemSnapshot,
    active_alerts: &[&ActiveAlert],
    alert_history: &[&AlertHistoryEntry],
    max_processes: usize,
) -> SystemReport {
    let top_procs = filter_and_sort_processes(
        &snapshot.processes,
        "",
        ProcessStatusFilter::All,
        ProcessSortColumn::Cpu,
        SortOrder::Descending,
        max_processes,
    );

    let processes = top_procs
        .into_iter()
        .map(|p| ProcessReportEntry {
            pid: p.pid,
            name: p.name.clone(),
            exe_path: p.exe_path.clone(),
            cpu_usage_percent: p.cpu_usage_percent,
            memory_bytes: p.memory_bytes,
            status: p.status,
            parent_pid: p.parent_pid,
            start_time_epoch: p.start_time_epoch,
            disk_read_bytes: p.disk_read_bytes,
            disk_written_bytes: p.disk_written_bytes,
            thread_count: p.thread_count,
        })
        .collect();

    SystemReport {
        tool: "SysPulse".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        collected_at: snapshot.collected_at,
        host: snapshot.host.clone(),
        cpu: snapshot.cpu.clone(),
        memory: snapshot.memory.clone(),
        disks: snapshot.disks.clone(),
        networks: snapshot.networks.clone(),
        total_rx_bytes_per_sec: snapshot.total_rx_bytes_per_sec,
        total_tx_bytes_per_sec: snapshot.total_tx_bytes_per_sec,
        total_process_count: snapshot.total_process_count,
        processes,
        active_alerts: active_alerts.iter().map(|a| (*a).clone()).collect(),
        recent_alert_history: alert_history.iter().take(50).map(|e| (*e).clone()).collect(),
    }
}

pub fn to_json_pretty(report: &SystemReport) -> Result<String, ExportError> {
    Ok(serde_json::to_string_pretty(report)?)
}

pub fn write_json_report(report: &SystemReport, path: &Path) -> Result<(), ExportError> {
    let content = to_json_pretty(report)?;
    fs::write(path, content).map_err(|source| ExportError::Io {
        path: path.to_path_buf(),
        source,
    })
}
