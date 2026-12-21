use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::errors::ConfigError;

/// Minimum allowed sampling interval in milliseconds.
/// OS CPU delta calculations require at least ~200 ms between snapshots to stay accurate.
pub const MIN_REFRESH_INTERVAL_MS: u64 = 200;
pub const MAX_REFRESH_INTERVAL_MS: u64 = 60_000;
pub const MIN_HISTORY_DURATION_SECONDS: u64 = 10;
pub const MAX_HISTORY_DURATION_SECONDS: u64 = 86_400;
pub const MIN_MAX_PROCESSES: usize = 1;
pub const MAX_MAX_PROCESSES: usize = 10_000;

/// Root configuration for SysPulse.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub monitoring: MonitoringConfig,
    pub display: DisplayConfig,
    pub alerts: AlertConfig,
}

/// Sampling, history retention, and process-list bounds.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct MonitoringConfig {
    pub refresh_interval_ms: u64,
    pub history_duration_seconds: u64,
    pub max_processes: usize,
}

impl Default for MonitoringConfig {
    fn default() -> Self {
        Self {
            refresh_interval_ms: 1000,
            history_duration_seconds: 300,
            max_processes: 100,
        }
    }
}

/// Terminal rendering preferences.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct DisplayConfig {
    pub show_colors: bool,
    pub show_statistics: bool,
    pub compact_mode: bool,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            show_colors: true,
            show_statistics: true,
            compact_mode: false,
        }
    }
}

/// Thresholds for the resource alert engine.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct AlertConfig {
    pub cpu_threshold: f64,
    pub memory_threshold: f64,
    pub disk_threshold: f64,
    pub network_threshold_mbps: f64,
}

impl Default for AlertConfig {
    fn default() -> Self {
        Self {
            cpu_threshold: 85.0,
            memory_threshold: 90.0,
            disk_threshold: 90.0,
            network_threshold_mbps: 100.0,
        }
    }
}

/// Optional CLI overrides layered on top of file or default configuration.
#[derive(Debug, Clone, Default)]
pub struct ConfigOverrides {
    pub refresh_interval_ms: Option<u64>,
    pub history_duration_seconds: Option<u64>,
    pub max_processes: Option<usize>,
    pub show_colors: Option<bool>,
    pub show_statistics: Option<bool>,
    pub compact_mode: Option<bool>,
    pub cpu_threshold: Option<f64>,
    pub memory_threshold: Option<f64>,
    pub disk_threshold: Option<f64>,
    pub network_threshold_mbps: Option<f64>,
}

impl Config {
    /// Parses a TOML string and validates every field.
    pub fn from_toml_str(content: &str, source_path: &Path) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(content).map_err(|source| ConfigError::Parse {
            path: source_path.to_path_buf(),
            source,
        })?;
        config.validate()?;
        Ok(config)
    }

    /// Loads and validates configuration from an explicit TOML path.
    pub fn from_file(path: &Path) -> Result<Self, ConfigError> {
        let raw = fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_toml_str(&raw, path)
    }

    /// Discovers configuration using explicit path, `./syspulse.toml`, or XDG config path.
    /// Falls back to defaults only when `explicit_path` is `None` and no standard file exists.
    pub fn load_with_discovery(
        explicit_path: Option<&Path>,
    ) -> Result<(Self, Option<PathBuf>), ConfigError> {
        if let Some(path) = explicit_path {
            let cfg = Self::from_file(path)?;
            return Ok((cfg, Some(path.to_path_buf())));
        }

        for candidate in default_config_candidates() {
            if candidate.exists() {
                let cfg = Self::from_file(&candidate)?;
                return Ok((cfg, Some(candidate)));
            }
        }

        let cfg = Self::default();
        cfg.validate()?;
        Ok((cfg, None))
    }

    /// Applies CLI overrides and re-validates the resulting configuration.
    pub fn apply_overrides(&mut self, overrides: &ConfigOverrides) -> Result<(), ConfigError> {
        if let Some(v) = overrides.refresh_interval_ms {
            self.monitoring.refresh_interval_ms = v;
        }
        if let Some(v) = overrides.history_duration_seconds {
            self.monitoring.history_duration_seconds = v;
        }
        if let Some(v) = overrides.max_processes {
            self.monitoring.max_processes = v;
        }
        if let Some(v) = overrides.show_colors {
            self.display.show_colors = v;
        }
        if let Some(v) = overrides.show_statistics {
            self.display.show_statistics = v;
        }
        if let Some(v) = overrides.compact_mode {
            self.display.compact_mode = v;
        }
        if let Some(v) = overrides.cpu_threshold {
            self.alerts.cpu_threshold = v;
        }
        if let Some(v) = overrides.memory_threshold {
            self.alerts.memory_threshold = v;
        }
        if let Some(v) = overrides.disk_threshold {
            self.alerts.disk_threshold = v;
        }
        if let Some(v) = overrides.network_threshold_mbps {
            self.alerts.network_threshold_mbps = v;
        }
        self.validate()
    }

    /// Validates all configuration bounds and floating-point invariants.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let interval = self.monitoring.refresh_interval_ms;
        if !(MIN_REFRESH_INTERVAL_MS..=MAX_REFRESH_INTERVAL_MS).contains(&interval) {
            return Err(ConfigError::Validation {
                field: "monitoring.refresh_interval_ms".to_string(),
                value: interval.to_string(),
                reason: format!(
                    "must be between {MIN_REFRESH_INTERVAL_MS} and {MAX_REFRESH_INTERVAL_MS} ms (OS CPU deltas need >= {MIN_REFRESH_INTERVAL_MS} ms)"
                ),
            });
        }

        let duration = self.monitoring.history_duration_seconds;
        if !(MIN_HISTORY_DURATION_SECONDS..=MAX_HISTORY_DURATION_SECONDS).contains(&duration) {
            return Err(ConfigError::Validation {
                field: "monitoring.history_duration_seconds".to_string(),
                value: duration.to_string(),
                reason: format!(
                    "must be between {MIN_HISTORY_DURATION_SECONDS} and {MAX_HISTORY_DURATION_SECONDS} seconds"
                ),
            });
        }

        let max_procs = self.monitoring.max_processes;
        if !(MIN_MAX_PROCESSES..=MAX_MAX_PROCESSES).contains(&max_procs) {
            return Err(ConfigError::Validation {
                field: "monitoring.max_processes".to_string(),
                value: max_procs.to_string(),
                reason: format!(
                    "must be between {MIN_MAX_PROCESSES} and {MAX_MAX_PROCESSES}"
                ),
            });
        }

        validate_percentage("alerts.cpu_threshold", self.alerts.cpu_threshold)?;
        validate_percentage("alerts.memory_threshold", self.alerts.memory_threshold)?;
        validate_percentage("alerts.disk_threshold", self.alerts.disk_threshold)?;

        let net = self.alerts.network_threshold_mbps;
        if !net.is_finite() || net <= 0.0 || net > 1_000_000.0 {
            return Err(ConfigError::Validation {
                field: "alerts.network_threshold_mbps".to_string(),
                value: net.to_string(),
                reason: "must be a finite number in (0.0, 1000000.0] Mbps".to_string(),
            });
        }

        Ok(())
    }

    /// Number of historical samples needed to retain `history_duration_seconds` at `refresh_interval_ms`.
    pub fn history_capacity(&self) -> usize {
        let total_ms = self
            .monitoring
            .history_duration_seconds
            .saturating_mul(1000);
        let interval = self.monitoring.refresh_interval_ms.max(1);
        let samples = total_ms.div_ceil(interval);
        (samples as usize).clamp(1, 50_000)
    }
}

fn validate_percentage(field: &str, value: f64) -> Result<(), ConfigError> {
    if !value.is_finite() || value <= 0.0 || value > 100.0 {
        return Err(ConfigError::Validation {
            field: field.to_string(),
            value: value.to_string(),
            reason: "must be a finite percentage in (0.0, 100.0]".to_string(),
        });
    }
    Ok(())
}

fn default_config_candidates() -> Vec<PathBuf> {
    let mut candidates = vec![PathBuf::from("syspulse.toml")];

    if let Ok(xdg_config) = env::var("XDG_CONFIG_HOME") {
        if !xdg_config.trim().is_empty() {
            candidates.push(PathBuf::from(xdg_config).join("syspulse").join("config.toml"));
        }
    }

    if let Ok(home) = env::var("HOME") {
        if !home.trim().is_empty() {
            candidates.push(
                PathBuf::from(home)
                    .join(".config")
                    .join("syspulse")
                    .join("config.toml"),
            );
        }
    }

    candidates
}
