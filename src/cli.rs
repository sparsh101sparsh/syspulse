use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

use crate::config::ConfigOverrides;

#[derive(Debug, Parser)]
#[command(
    name = "syspulse",
    version,
    about = "Real-time terminal system resource monitor and diagnostic exporter"
)]
pub struct Cli {
    /// Path to TOML configuration file
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Override refresh interval in milliseconds (200..=60000)
    #[arg(long, global = true, value_name = "MS")]
    pub interval: Option<u64>,

    /// Override historical retention duration in seconds (10..=86400)
    #[arg(long, global = true, value_name = "SECONDS")]
    pub history_duration: Option<u64>,

    /// Override maximum processes displayed or exported (1..=10000)
    #[arg(long, global = true, value_name = "COUNT")]
    pub max_processes: Option<usize>,

    /// Disable terminal colors
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Enable compact layout
    #[arg(long, global = true)]
    pub compact: bool,

    /// Override CPU alert threshold percentage
    #[arg(long, global = true, value_name = "PERCENT")]
    pub cpu_threshold: Option<f64>,

    /// Override memory alert threshold percentage
    #[arg(long, global = true, value_name = "PERCENT")]
    pub memory_threshold: Option<f64>,

    /// Override disk alert threshold percentage
    #[arg(long, global = true, value_name = "PERCENT")]
    pub disk_threshold: Option<f64>,

    /// Override network throughput alert threshold in Mbps
    #[arg(long, global = true, value_name = "MBPS")]
    pub network_threshold_mbps: Option<f64>,

    /// Write optional tracing diagnostics to a file (never to stdout during TUI)
    #[arg(long, global = true, value_name = "PATH")]
    pub log_file: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Collect a real-time system snapshot and export it as JSON or text
    Export(ExportArgs),
    /// Validate configuration loading and overrides without launching the TUI
    CheckConfig,
}

#[derive(Debug, Args)]
pub struct ExportArgs {
    /// Output format: json or text
    #[arg(long, short = 'f', default_value = "json")]
    pub format: String,

    /// Destination file path (prints to stdout if omitted or '-')
    #[arg(long, short = 'o', value_name = "PATH")]
    pub output: Option<PathBuf>,
}

impl Cli {
    pub fn to_overrides(&self) -> ConfigOverrides {
        ConfigOverrides {
            refresh_interval_ms: self.interval,
            history_duration_seconds: self.history_duration,
            max_processes: self.max_processes,
            show_colors: self.no_color.then_some(false),
            show_statistics: None,
            compact_mode: self.compact.then_some(true),
            cpu_threshold: self.cpu_threshold,
            memory_threshold: self.memory_threshold,
            disk_threshold: self.disk_threshold,
            network_threshold_mbps: self.network_threshold_mbps,
        }
    }
}
