pub mod json;
pub mod report;

use std::path::Path;

use chrono::{DateTime, Utc};

use crate::alerts::{ActiveAlert, AlertHistoryEntry};
use crate::collectors::SystemSnapshot;
use crate::errors::ExportError;

use self::json::{build_report, to_json_pretty, write_json_report, SystemReport};
use self::report::{format_text_report, write_text_report};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Json,
    Text,
}

impl ExportFormat {
    pub fn parse(raw: &str) -> Result<Self, ExportError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "json" => Ok(Self::Json),
            "text" | "txt" => Ok(Self::Text),
            other => Err(ExportError::InvalidFormat(other.to_string())),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Text => "txt",
        }
    }
}

/// Builds a snapshot report and formats it as a string without writing to disk.
pub fn render_report_string(
    snapshot: &SystemSnapshot,
    active_alerts: &[&ActiveAlert],
    alert_history: &[&AlertHistoryEntry],
    max_processes: usize,
    format: ExportFormat,
) -> Result<String, ExportError> {
    let report = build_report(snapshot, active_alerts, alert_history, max_processes);
    match format {
        ExportFormat::Json => to_json_pretty(&report),
        ExportFormat::Text => Ok(format_text_report(&report)),
    }
}

/// Writes a formatted system report to `output_path`.
pub fn write_report_file(
    snapshot: &SystemSnapshot,
    active_alerts: &[&ActiveAlert],
    alert_history: &[&AlertHistoryEntry],
    max_processes: usize,
    format: ExportFormat,
    output_path: &Path,
) -> Result<SystemReport, ExportError> {
    let report = build_report(snapshot, active_alerts, alert_history, max_processes);
    match format {
        ExportFormat::Json => write_json_report(&report, output_path)?,
        ExportFormat::Text => write_text_report(&report, output_path)?,
    }
    Ok(report)
}

/// Generates a filesystem-safe timestamped filename for interactive TUI exports.
pub fn default_export_filename(format: ExportFormat, timestamp: DateTime<Utc>) -> String {
    format!(
        "syspulse-report-{}.{}",
        timestamp.format("%Y%m%d-%H%M%S"),
        format.extension()
    )
}
