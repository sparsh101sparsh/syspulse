use crate::alerts::{ActiveAlert, AlertEngine, AlertHistoryEntry};
use crate::collectors::disks::aggregate_disk_usage_percent;
use crate::collectors::SystemSnapshot;
use crate::config::Config;
use crate::metrics::history::HistoryEngine;

/// Coordinates ingestion of fresh system snapshots into historical storage and alert evaluation.
#[derive(Debug, Clone)]
pub struct MetricsAggregator {
    pub history: HistoryEngine,
    pub alerts: AlertEngine,
    pub latest_snapshot: Option<SystemSnapshot>,
    pub aggregate_disk_percent: f64,
}

impl MetricsAggregator {
    pub fn new(config: &Config) -> Self {
        Self {
            history: HistoryEngine::new(config.history_capacity()),
            alerts: AlertEngine::new(config.alerts.clone()),
            latest_snapshot: None,
            aggregate_disk_percent: 0.0,
        }
    }

    /// Records a newly collected snapshot, updates history, evaluates alerts,
    /// and returns any alert state transitions emitted on this tick.
    pub fn ingest(&mut self, snapshot: SystemSnapshot) -> Vec<AlertHistoryEntry> {
        self.aggregate_disk_percent = aggregate_disk_usage_percent(&snapshot.disks);
        self.history.record_snapshot(&snapshot);
        let events = self.alerts.evaluate(&snapshot);
        self.latest_snapshot = Some(snapshot);
        events
    }

    pub fn active_alerts(&self) -> Vec<&ActiveAlert> {
        self.alerts.active_alerts()
    }
}
