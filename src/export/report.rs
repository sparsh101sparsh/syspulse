use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::collectors::{format_bytes, format_duration, format_rate};
use crate::errors::ExportError;

use super::json::SystemReport;

/// Formats a `SystemReport` as a clean human-readable plain-text diagnostic report.
pub fn format_text_report(report: &SystemReport) -> String {
    let mut out = String::with_capacity(4096);

    let _ = writeln!(out, "SysPulse v{} System Report", report.version);
    let _ = writeln!(out, "Generated: {}", report.collected_at.to_rfc3339());
    let _ = writeln!(out, "================================================================");

    let _ = writeln!(out, "\n[SYSTEM]");
    let _ = writeln!(out, "Hostname:       {}", report.host.hostname);
    let _ = writeln!(
        out,
        "OS:             {} {} (kernel {})",
        report.host.os_name, report.host.os_version, report.host.kernel_version
    );
    let _ = writeln!(out, "Architecture:   {}", report.host.architecture);
    let _ = writeln!(
        out,
        "Uptime:         {}",
        format_duration(report.host.uptime_seconds)
    );
    let _ = writeln!(out, "CPU Model:      {}", report.host.cpu_brand);
    let _ = writeln!(
        out,
        "Cores:          {} logical ({} physical)",
        report.host.logical_cores,
        report
            .host
            .physical_cores
            .map(|c| c.to_string())
            .unwrap_or_else(|| "N/A".to_string())
    );

    let _ = writeln!(out, "\n[CPU]");
    let _ = writeln!(out, "Overall Usage:  {:.1}%", report.cpu.overall_usage_percent);
    let _ = writeln!(
        out,
        "Frequency:      {}",
        report
            .cpu
            .frequency_mhz
            .map(|f| format!("{f} MHz"))
            .unwrap_or_else(|| "N/A".to_string())
    );
    let _ = writeln!(
        out,
        "Temperature:    {}",
        report
            .cpu
            .temperature_celsius
            .map(|t| format!("{t:.1} C"))
            .unwrap_or_else(|| "N/A".to_string())
    );
    let _ = writeln!(
        out,
        "Load Average:   {:.2}, {:.2}, {:.2} (1m, 5m, 15m)",
        report.cpu.load_avg_1m, report.cpu.load_avg_5m, report.cpu.load_avg_15m
    );

    let _ = writeln!(out, "\n[MEMORY]");
    let _ = writeln!(
        out,
        "RAM Total:      {}",
        format_bytes(report.memory.total_bytes)
    );
    let _ = writeln!(
        out,
        "RAM Used:       {} ({:.1}%)",
        format_bytes(report.memory.used_bytes),
        report.memory.usage_percent
    );
    let _ = writeln!(
        out,
        "RAM Available:  {}",
        format_bytes(report.memory.available_bytes)
    );
    let _ = writeln!(
        out,
        "RAM Free:       {}",
        report
            .memory
            .free_bytes
            .map(format_bytes)
            .unwrap_or_else(|| "N/A".to_string())
    );
    let _ = writeln!(
        out,
        "Swap:           {} / {} ({:.1}%)",
        format_bytes(report.memory.swap_used_bytes),
        format_bytes(report.memory.swap_total_bytes),
        report.memory.swap_usage_percent
    );

    let _ = writeln!(out, "\n[DISKS]");
    if report.disks.is_empty() {
        let _ = writeln!(out, "(no mounted disks detected)");
    } else {
        for disk in &report.disks {
            let fs = disk.file_system.as_deref().unwrap_or("N/A");
            let _ = writeln!(
                out,
                "{:<20} {:<10} {:>10} / {:>10} ({:>5.1}%)  {}",
                disk.mount_point,
                fs,
                format_bytes(disk.used_bytes),
                format_bytes(disk.total_bytes),
                disk.usage_percent,
                disk.name
            );
        }
    }

    let _ = writeln!(out, "\n[NETWORK]");
    let _ = writeln!(
        out,
        "Aggregate Rate: RX {}  |  TX {}",
        format_rate(report.total_rx_bytes_per_sec),
        format_rate(report.total_tx_bytes_per_sec)
    );
    for iface in &report.networks {
        let _ = writeln!(
            out,
            "{:<12} RX: {:>10}/s (total {})  TX: {:>10}/s (total {})  err: {}/{}",
            iface.interface_name,
            format_rate(iface.rx_bytes_per_sec).trim_end_matches("/s"),
            format_bytes(iface.total_rx_bytes),
            format_rate(iface.tx_bytes_per_sec).trim_end_matches("/s"),
            format_bytes(iface.total_tx_bytes),
            iface.total_rx_errors,
            iface.total_tx_errors
        );
    }

    let _ = writeln!(out, "\n[ACTIVE ALERTS]");
    if report.active_alerts.is_empty() {
        let _ = writeln!(out, "None");
    } else {
        for alert in &report.active_alerts {
            let _ = writeln!(out, "[{}] {}: {}", alert.severity, alert.key, alert.message);
        }
    }

    let _ = writeln!(
        out,
        "\n[TOP PROCESSES] (showing {} of {} running)",
        report.processes.len(),
        report.total_process_count
    );
    let _ = writeln!(
        out,
        "{:<8} {:<24} {:>8} {:>11} {:<10}",
        "PID", "NAME", "CPU%", "MEMORY", "STATUS"
    );
    for proc_entry in &report.processes {
        let _ = writeln!(
            out,
            "{:<8} {:<24} {:>7.1}% {:>11} {:<10}",
            proc_entry.pid,
            truncate_str(&proc_entry.name, 24),
            proc_entry.cpu_usage_percent,
            format_bytes(proc_entry.memory_bytes),
            proc_entry.status
        );
    }

    out
}

pub fn write_text_report(report: &SystemReport, path: &Path) -> Result<(), ExportError> {
    let content = format_text_report(report);
    fs::write(path, content).map_err(|source| ExportError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}
