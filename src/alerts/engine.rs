use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::collectors::{bytes_per_sec_to_mbps, SystemSnapshot};
use crate::config::AlertConfig;
use crate::metrics::history::RingBuffer;

const DEFAULT_ALERT_HISTORY_CAPACITY: usize = 256;

/// Identifies a distinct alert condition so transitions can be tracked without spam.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum AlertKey {
    Cpu,
    Memory,
    Disk { mount_point: String },
    Network,
}

impl std::fmt::Display for AlertKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cpu => write!(f, "CPU"),
            Self::Memory => write!(f, "Memory"),
            Self::Disk { mount_point } => write!(f, "Disk ({mount_point})"),
            Self::Network => write!(f, "Network"),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum AlertSeverity {
    Warning,
    Critical,
}

impl std::fmt::Display for AlertSeverity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Warning => write!(f, "WARNING"),
            Self::Critical => write!(f, "CRITICAL"),
        }
    }
}

/// Currently active threshold violation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ActiveAlert {
    pub key: AlertKey,
    pub severity: AlertSeverity,
    pub message: String,
    pub current_value: f64,
    pub peak_value: f64,
    pub threshold: f64,
    pub unit: String,
    pub triggered_at: DateTime<Utc>,
}

/// State transition recorded in alert history.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum AlertEventKind {
    Triggered,
    Cleared,
}

impl std::fmt::Display for AlertEventKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Triggered => write!(f, "TRIGGERED"),
            Self::Cleared => write!(f, "CLEARED"),
        }
    }
}

/// Historical record of an alert transition (activation or clearing).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AlertHistoryEntry {
    pub timestamp: DateTime<Utc>,
    pub key: AlertKey,
    pub event: AlertEventKind,
    pub severity: AlertSeverity,
    pub value: f64,
    pub threshold: f64,
    pub unit: String,
    pub message: String,
}

/// Evaluates system snapshots against configured thresholds with transition-only notifications.
#[derive(Debug, Clone)]
pub struct AlertEngine {
    config: AlertConfig,
    active: HashMap<AlertKey, ActiveAlert>,
    history: RingBuffer<AlertHistoryEntry>,
}

impl AlertEngine {
    pub fn new(config: AlertConfig) -> Self {
        Self {
            config,
            active: HashMap::new(),
            history: RingBuffer::new(DEFAULT_ALERT_HISTORY_CAPACITY),
        }
    }

    pub fn config(&self) -> &AlertConfig {
        &self.config
    }

    pub fn update_config(&mut self, config: AlertConfig) {
        self.config = config;
    }

    /// Evaluates one snapshot, activating new breaches and clearing resolved alerts.
    /// Returns newly emitted transition events from this evaluation cycle.
    pub fn evaluate(&mut self, snapshot: &SystemSnapshot) -> Vec<AlertHistoryEntry> {
        let mut events = Vec::new();
        let ts = snapshot.collected_at;

        // 1. CPU threshold check
        self.evaluate_scalar(
            AlertKey::Cpu,
            snapshot.cpu.overall_usage_percent,
            self.config.cpu_threshold,
            "%",
            ts,
            |cur, thr| format!("CPU utilization exceeded {thr:.1}% (current: {cur:.1}%)"),
            |cur, thr| format!("CPU utilization returned below {thr:.1}% (current: {cur:.1}%)"),
            &mut events,
        );

        // 2. Memory threshold check
        self.evaluate_scalar(
            AlertKey::Memory,
            snapshot.memory.usage_percent,
            self.config.memory_threshold,
            "%",
            ts,
            |cur, thr| format!("Memory utilization exceeded {thr:.1}% (current: {cur:.1}%)"),
            |cur, thr| format!("Memory utilization returned below {thr:.1}% (current: {cur:.1}%)"),
            &mut events,
        );

        // 3. Disk threshold checks (skip read-only volumes such as mounted ISOs or immutable OS snapshots)
        let mut seen_disk_keys = HashSet::new();
        for disk in &snapshot.disks {
            if disk.total_bytes == 0 || disk.is_read_only {
                continue;
            }
            let key = AlertKey::Disk {
                mount_point: disk.mount_point.clone(),
            };
            seen_disk_keys.insert(key.clone());
            let mount = disk.mount_point.clone();

            self.evaluate_scalar(
                key,
                disk.usage_percent,
                self.config.disk_threshold,
                "%",
                ts,
                |cur, thr| format!("Disk {mount} usage exceeded {thr:.1}% (current: {cur:.1}%)"),
                |cur, thr| {
                    format!("Disk {mount} usage returned below {thr:.1}% (current: {cur:.1}%)")
                },
                &mut events,
            );
        }

        // Clear any active disk alerts for volumes that unmounted.
        let disappeared_disks: Vec<AlertKey> = self
            .active
            .keys()
            .filter(|k| matches!(k, AlertKey::Disk { .. }) && !seen_disk_keys.contains(k))
            .cloned()
            .collect();
        for key in disappeared_disks {
            if let Some(prev) = self.active.remove(&key) {
                let entry = AlertHistoryEntry {
                    timestamp: ts,
                    key: key.clone(),
                    event: AlertEventKind::Cleared,
                    severity: prev.severity,
                    value: 0.0,
                    threshold: prev.threshold,
                    unit: prev.unit,
                    message: format!("{key} unmounted; alert cleared"),
                };
                self.history.push(entry.clone());
                events.push(entry);
            }
        }

        // 4. Network throughput check (combined RX + TX in Mbps)
        let net_mbps = bytes_per_sec_to_mbps(
            snapshot.total_rx_bytes_per_sec + snapshot.total_tx_bytes_per_sec,
        );
        self.evaluate_scalar(
            AlertKey::Network,
            net_mbps,
            self.config.network_threshold_mbps,
            "Mbps",
            ts,
            |cur, thr| format!("Network throughput exceeded {thr:.1} Mbps (current: {cur:.1} Mbps)"),
            |cur, thr| {
                format!("Network throughput returned below {thr:.1} Mbps (current: {cur:.1} Mbps)")
            },
            &mut events,
        );

        events
    }

    #[allow(clippy::too_many_arguments)]
    fn evaluate_scalar<FTrig, FClear>(
        &mut self,
        key: AlertKey,
        current_value: f64,
        threshold: f64,
        unit: &str,
        timestamp: DateTime<Utc>,
        trigger_msg: FTrig,
        clear_msg: FClear,
        emitted: &mut Vec<AlertHistoryEntry>,
    ) where
        FTrig: FnOnce(f64, f64) -> String,
        FClear: FnOnce(f64, f64) -> String,
    {
        if !current_value.is_finite() {
            return;
        }

        let severity = if current_value >= threshold + 10.0 || current_value >= 97.0 && unit == "%" {
            AlertSeverity::Critical
        } else {
            AlertSeverity::Warning
        };

        if current_value > threshold {
            if let Some(existing) = self.active.get_mut(&key) {
                existing.current_value = current_value;
                if current_value > existing.peak_value {
                    existing.peak_value = current_value;
                }
                existing.severity = severity;
                existing.threshold = threshold;
                existing.message = trigger_msg(current_value, threshold);
            } else {
                let message = trigger_msg(current_value, threshold);
                let alert = ActiveAlert {
                    key: key.clone(),
                    severity,
                    message: message.clone(),
                    current_value,
                    peak_value: current_value,
                    threshold,
                    unit: unit.to_string(),
                    triggered_at: timestamp,
                };
                self.active.insert(key.clone(), alert);

                let entry = AlertHistoryEntry {
                    timestamp,
                    key,
                    event: AlertEventKind::Triggered,
                    severity,
                    value: current_value,
                    threshold,
                    unit: unit.to_string(),
                    message,
                };
                self.history.push(entry.clone());
                emitted.push(entry);
            }
        } else if current_value < threshold {
            if let Some(prev) = self.active.remove(&key) {
                let message = clear_msg(current_value, threshold);
                let entry = AlertHistoryEntry {
                    timestamp,
                    key,
                    event: AlertEventKind::Cleared,
                    severity: prev.severity,
                    value: current_value,
                    threshold,
                    unit: unit.to_string(),
                    message,
                };
                self.history.push(entry.clone());
                emitted.push(entry);
            }
        }
    }

    pub fn active_alerts(&self) -> Vec<&ActiveAlert> {
        let mut list: Vec<&ActiveAlert> = self.active.values().collect();
        list.sort_by_key(|a| a.key.to_string());
        list
    }

    pub fn history(&self) -> Vec<&AlertHistoryEntry> {
        self.history.iter().rev().collect()
    }

    pub fn is_active(&self, key: &AlertKey) -> bool {
        self.active.contains_key(key)
    }
}
