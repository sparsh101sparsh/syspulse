use std::collections::{HashMap, HashSet, VecDeque};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::collectors::{ProcessEntry, SystemSnapshot};

use super::statistics::{compute_stats, SeriesStats, SessionPeaks};

/// Fixed-capacity ring buffer that automatically evicts oldest entries when full.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RingBuffer<T> {
    capacity: usize,
    buffer: VecDeque<T>,
}

impl<T> RingBuffer<T> {
    /// Creates a bounded ring buffer with at least capacity 1.
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            buffer: VecDeque::with_capacity(cap),
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// Inserts a new item, evicting the oldest item if at capacity.
    pub fn push(&mut self, item: T) {
        if self.buffer.len() >= self.capacity {
            self.buffer.pop_front();
        }
        self.buffer.push_back(item);
    }

    pub fn iter(&self) -> std::collections::vec_deque::Iter<'_, T> {
        self.buffer.iter()
    }

    pub fn latest(&self) -> Option<&T> {
        self.buffer.back()
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
    }
}

/// Selectable time horizons for historical charts and statistics.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum TimeWindow {
    Sec30,
    Min1,
    Min5,
    All,
}

impl TimeWindow {
    pub fn next(self) -> Self {
        match self {
            Self::Sec30 => Self::Min1,
            Self::Min1 => Self::Min5,
            Self::Min5 => Self::All,
            Self::All => Self::Sec30,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sec30 => "30s",
            Self::Min1 => "1m",
            Self::Min5 => "5m",
            Self::All => "All",
        }
    }

    pub fn duration(self) -> Option<Duration> {
        match self {
            Self::Sec30 => Some(Duration::seconds(30)),
            Self::Min1 => Some(Duration::seconds(60)),
            Self::Min5 => Some(Duration::seconds(300)),
            Self::All => None,
        }
    }
}

/// Single time-series datapoint capturing system-wide resource usage.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SystemSample {
    pub timestamp: DateTime<Utc>,
    pub cpu_percent: f64,
    pub per_core_percent: Vec<f64>,
    pub memory_percent: f64,
    pub swap_percent: f64,
    pub rx_bytes_per_sec: f64,
    pub tx_bytes_per_sec: f64,
}

/// Composite key distinguishing a process instance across PID reuse.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct ProcessInstanceKey {
    pub pid: u32,
    pub start_time_epoch: u64,
    /// Used only when the OS reports `start_time == 0` (e.g., certain kernel threads).
    pub fallback_name: Option<String>,
}

impl ProcessInstanceKey {
    pub fn from_entry(entry: &ProcessEntry) -> Self {
        Self {
            pid: entry.pid,
            start_time_epoch: entry.start_time_epoch,
            fallback_name: (entry.start_time_epoch == 0).then(|| entry.name.clone()),
        }
    }
}

/// Single time-series sample for an individual process.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProcessSample {
    pub timestamp: DateTime<Utc>,
    pub cpu_percent: f64,
    pub memory_bytes: u64,
    pub disk_read_bytes: Option<u64>,
    pub disk_written_bytes: Option<u64>,
}

/// Bounded resource history for one specific process instance.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProcessHistory {
    pub key: ProcessInstanceKey,
    pub name: String,
    pub exe_path: Option<String>,
    pub samples: RingBuffer<ProcessSample>,
    pub terminated: bool,
    pub terminated_at: Option<DateTime<Utc>>,
    pub last_seen_at: DateTime<Utc>,
    pub pinned: bool,
}

/// Maintains bounded system-wide and per-process resource history.
#[derive(Debug, Clone)]
pub struct HistoryEngine {
    samples: RingBuffer<SystemSample>,
    peaks: SessionPeaks,
    process_sample_capacity: usize,
    max_process_entries: usize,
    max_terminated_entries: usize,
    process_histories: HashMap<ProcessInstanceKey, ProcessHistory>,
}

impl HistoryEngine {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            samples: RingBuffer::new(cap),
            peaks: SessionPeaks::default(),
            process_sample_capacity: cap.min(300),
            max_process_entries: 1500,
            max_terminated_entries: 128,
            process_histories: HashMap::new(),
        }
    }

    pub fn capacity(&self) -> usize {
        self.samples.capacity()
    }

    pub fn sample_count(&self) -> usize {
        self.samples.len()
    }

    pub fn peaks(&self) -> SessionPeaks {
        self.peaks
    }

    /// Records a `SystemSnapshot` into both the system history and process histories.
    pub fn record_snapshot(&mut self, snapshot: &SystemSnapshot) {
        let per_core_percent = snapshot
            .cpu
            .cores
            .iter()
            .map(|c| c.usage_percent)
            .collect();

        let sample = SystemSample {
            timestamp: snapshot.collected_at,
            cpu_percent: snapshot.cpu.overall_usage_percent,
            per_core_percent,
            memory_percent: snapshot.memory.usage_percent,
            swap_percent: snapshot.memory.swap_usage_percent,
            rx_bytes_per_sec: snapshot.total_rx_bytes_per_sec,
            tx_bytes_per_sec: snapshot.total_tx_bytes_per_sec,
        };

        self.peaks.update(
            sample.cpu_percent,
            sample.memory_percent,
            sample.swap_percent,
            sample.rx_bytes_per_sec,
            sample.tx_bytes_per_sec,
        );
        self.samples.push(sample);
        self.record_processes(snapshot.collected_at, &snapshot.processes);
    }

    fn record_processes(&mut self, timestamp: DateTime<Utc>, processes: &[ProcessEntry]) {
        let mut active_keys = HashSet::with_capacity(processes.len());

        for proc_entry in processes {
            let key = ProcessInstanceKey::from_entry(proc_entry);
            active_keys.insert(key.clone());

            let sample = ProcessSample {
                timestamp,
                cpu_percent: proc_entry.cpu_usage_percent,
                memory_bytes: proc_entry.memory_bytes,
                disk_read_bytes: proc_entry.disk_read_bytes,
                disk_written_bytes: proc_entry.disk_written_bytes,
            };

            if let Some(existing) = self.process_histories.get_mut(&key) {
                existing.name = proc_entry.name.clone();
                if existing.exe_path.is_none() {
                    existing.exe_path = proc_entry.exe_path.clone();
                }
                existing.terminated = false;
                existing.terminated_at = None;
                existing.last_seen_at = timestamp;
                existing.samples.push(sample);
            } else if self.process_histories.len() < self.max_process_entries {
                let mut ring = RingBuffer::new(self.process_sample_capacity);
                ring.push(sample);
                self.process_histories.insert(
                    key.clone(),
                    ProcessHistory {
                        key,
                        name: proc_entry.name.clone(),
                        exe_path: proc_entry.exe_path.clone(),
                        samples: ring,
                        terminated: false,
                        terminated_at: None,
                        last_seen_at: timestamp,
                        pinned: false,
                    },
                );
            }
        }

        // Preserve history for exited processes, marking them terminated.
        for (key, hist) in &mut self.process_histories {
            if !active_keys.contains(key) && !hist.terminated {
                hist.terminated = true;
                hist.terminated_at = Some(timestamp);
            }
        }

        self.evict_excess_terminated();
    }

    fn evict_excess_terminated(&mut self) {
        let terminated_count = self
            .process_histories
            .values()
            .filter(|h| h.terminated && !h.pinned)
            .count();

        if terminated_count <= self.max_terminated_entries {
            return;
        }

        let excess = terminated_count - self.max_terminated_entries;
        let mut candidates: Vec<(ProcessInstanceKey, DateTime<Utc>)> = self
            .process_histories
            .iter()
            .filter(|(_, h)| h.terminated && !h.pinned)
            .map(|(k, h)| (k.clone(), h.terminated_at.unwrap_or(h.last_seen_at)))
            .collect();

        candidates.sort_by_key(|(_, ts)| *ts);
        for (key, _) in candidates.into_iter().take(excess) {
            self.process_histories.remove(&key);
        }
    }

    /// Marks a specific process instance as pinned so its terminated history is kept.
    pub fn pin_process(&mut self, key: &ProcessInstanceKey) {
        if let Some(hist) = self.process_histories.get_mut(key) {
            hist.pinned = true;
        }
    }

    /// Returns all samples falling within the requested `TimeWindow` relative to the latest sample.
    pub fn samples_in_window(&self, window: TimeWindow) -> Vec<&SystemSample> {
        let Some(latest) = self.samples.latest() else {
            return Vec::new();
        };
        match window.duration() {
            None => self.samples.iter().collect(),
            Some(dur) => {
                let cutoff = latest.timestamp - dur;
                self.samples
                    .iter()
                    .filter(|s| s.timestamp >= cutoff)
                    .collect()
            }
        }
    }

    pub fn cpu_stats(&self, window: TimeWindow) -> Option<SeriesStats> {
        let slice = self.samples_in_window(window);
        compute_stats(slice.into_iter().map(|s| s.cpu_percent))
    }

    pub fn memory_stats(&self, window: TimeWindow) -> Option<SeriesStats> {
        let slice = self.samples_in_window(window);
        compute_stats(slice.into_iter().map(|s| s.memory_percent))
    }

    pub fn swap_stats(&self, window: TimeWindow) -> Option<SeriesStats> {
        let slice = self.samples_in_window(window);
        compute_stats(slice.into_iter().map(|s| s.swap_percent))
    }

    pub fn rx_stats(&self, window: TimeWindow) -> Option<SeriesStats> {
        let slice = self.samples_in_window(window);
        compute_stats(slice.into_iter().map(|s| s.rx_bytes_per_sec))
    }

    pub fn tx_stats(&self, window: TimeWindow) -> Option<SeriesStats> {
        let slice = self.samples_in_window(window);
        compute_stats(slice.into_iter().map(|s| s.tx_bytes_per_sec))
    }

    pub fn core_stats(&self, core_index: usize, window: TimeWindow) -> Option<SeriesStats> {
        let slice = self.samples_in_window(window);
        compute_stats(
            slice
                .into_iter()
                .filter_map(|s| s.per_core_percent.get(core_index).copied()),
        )
    }

    pub fn process_history(&self, key: &ProcessInstanceKey) -> Option<&ProcessHistory> {
        self.process_histories.get(key)
    }

    /// Finds the most recent history entry matching `pid` (including recently terminated ones).
    pub fn latest_history_for_pid(&self, pid: u32) -> Option<&ProcessHistory> {
        self.process_histories
            .values()
            .filter(|h| h.key.pid == pid)
            .max_by_key(|h| (!h.terminated, h.last_seen_at))
    }

    pub fn terminated_process_histories(&self) -> Vec<&ProcessHistory> {
        let mut list: Vec<&ProcessHistory> = self
            .process_histories
            .values()
            .filter(|h| h.terminated)
            .collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.last_seen_at));
        list
    }
}
