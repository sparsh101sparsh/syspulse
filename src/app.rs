use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::Utc;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::alerts::AlertHistoryEntry;
use crate::collectors::processes::{
    filter_and_sort_processes, ProcessSortColumn, ProcessStatusFilter, SortOrder,
};
use crate::collectors::{DiskMetrics, NetworkMetrics, ProcessEntry, SystemSnapshot};
use crate::config::Config;
use crate::events::CollectorEvent;
use crate::export::{default_export_filename, write_report_file, ExportFormat};
use crate::metrics::aggregator::MetricsAggregator;
use crate::metrics::history::{ProcessHistory, ProcessInstanceKey, TimeWindow};

/// Top-level views selectable via keys `1` through `6` or `Tab`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppView {
    Overview,
    Processes,
    Cpu,
    Memory,
    Disks,
    Network,
}

impl AppView {
    pub const ALL: [AppView; 6] = [
        AppView::Overview,
        AppView::Processes,
        AppView::Cpu,
        AppView::Memory,
        AppView::Disks,
        AppView::Network,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "1:Overview",
            Self::Processes => "2:Processes",
            Self::Cpu => "3:CPU",
            Self::Memory => "4:Memory",
            Self::Disks => "5:Disks",
            Self::Network => "6:Network",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Overview => 0,
            Self::Processes => 1,
            Self::Cpu => 2,
            Self::Memory => 3,
            Self::Disks => 4,
            Self::Network => 5,
        }
    }

    pub fn next(self) -> Self {
        let next_idx = (self.index() + 1) % Self::ALL.len();
        Self::ALL[next_idx]
    }

    pub fn prev(self) -> Self {
        let idx = self.index();
        let prev_idx = if idx == 0 {
            Self::ALL.len() - 1
        } else {
            idx - 1
        };
        Self::ALL[prev_idx]
    }
}

/// Active input modal or text entry state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputMode {
    Normal,
    ProcessSearch,
    DiskFilter,
    NetworkFilter,
    ConfirmKill { pid: u32, name: String },
    ExportPrompt,
    Help,
}

/// Transient message displayed in the footer status line.
#[derive(Debug, Clone)]
pub struct StatusNotice {
    pub text: String,
    pub is_error: bool,
    pub expires_at: Instant,
}

/// Commands that the main loop executes in response to `AppState::handle_key_event`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppAction {
    None,
    Quit,
    RefreshNow,
    TerminateProcess(u32),
    CopyToClipboard(String),
}

/// Central UI and metrics state model decoupled from terminal rendering.
pub struct AppState {
    pub config: Config,
    pub aggregator: MetricsAggregator,
    pub active_view: AppView,
    pub input_mode: InputMode,
    pub time_window: TimeWindow,
    pub should_quit: bool,

    // Processes view state
    pub process_search: String,
    pub process_status_filter: ProcessStatusFilter,
    pub process_sort_col: ProcessSortColumn,
    pub process_sort_order: SortOrder,
    pub selected_process_idx: usize,
    pub selected_process_key: Option<ProcessInstanceKey>,
    pub show_process_details: bool,

    // Disks view state
    pub disk_filter: String,
    pub hide_readonly_disks: bool,
    pub selected_disk_idx: usize,

    // Network view state
    pub network_filter: String,
    pub hide_loopback: bool,
    pub selected_network_idx: usize,

    pub status_notice: Option<StatusNotice>,
}

impl AppState {
    pub fn new(config: Config) -> Self {
        let aggregator = MetricsAggregator::new(&config);
        Self {
            config,
            aggregator,
            active_view: AppView::Overview,
            input_mode: InputMode::Normal,
            time_window: TimeWindow::Min1,
            should_quit: false,

            process_search: String::new(),
            process_status_filter: ProcessStatusFilter::All,
            process_sort_col: ProcessSortColumn::Cpu,
            process_sort_order: SortOrder::Descending,
            selected_process_idx: 0,
            selected_process_key: None,
            show_process_details: true,

            disk_filter: String::new(),
            hide_readonly_disks: false,
            selected_disk_idx: 0,

            network_filter: String::new(),
            hide_loopback: false,
            selected_network_idx: 0,

            status_notice: None,
        }
    }

    /// Applies an event produced by the background collector thread.
    pub fn apply_collector_event(&mut self, event: CollectorEvent) {
        match event {
            CollectorEvent::Snapshot(snapshot) => {
                let transitions = self.aggregator.ingest(*snapshot);
                self.reconcile_selections();
                if let Some(latest_alert) = transitions.last() {
                    self.notify_alert_transition(latest_alert);
                }
            }
            CollectorEvent::ProcessTerminated { pid, result } => match result {
                Ok(()) => self.set_status(format!("Sent SIGTERM to PID {pid}"), false),
                Err(err) => self.set_status(err.to_string(), true),
            },
        }
    }

    fn notify_alert_transition(&mut self, entry: &AlertHistoryEntry) {
        let is_err = matches!(entry.event, crate::alerts::AlertEventKind::Triggered);
        self.set_status(format!("[{}] {}", entry.event, entry.message), is_err);
    }

    pub fn set_status(&mut self, text: String, is_error: bool) {
        self.status_notice = Some(StatusNotice {
            text,
            is_error,
            expires_at: Instant::now() + Duration::from_secs(5),
        });
    }

    pub fn active_status(&self) -> Option<&StatusNotice> {
        self.status_notice
            .as_ref()
            .filter(|n| Instant::now() < n.expires_at)
    }

    pub fn latest_snapshot(&self) -> Option<&SystemSnapshot> {
        self.aggregator.latest_snapshot.as_ref()
    }

    /// Returns filtered and sorted process references without cloning `ProcessEntry` structs.
    pub fn visible_processes(&self) -> Vec<&ProcessEntry> {
        let Some(snap) = self.latest_snapshot() else {
            return Vec::new();
        };
        filter_and_sort_processes(
            &snap.processes,
            &self.process_search,
            self.process_status_filter,
            self.process_sort_col,
            self.process_sort_order,
            self.config.monitoring.max_processes,
        )
    }

    /// Returns filtered disks for the Disks view.
    pub fn visible_disks(&self) -> Vec<&DiskMetrics> {
        let Some(snap) = self.latest_snapshot() else {
            return Vec::new();
        };
        let q = self.disk_filter.trim().to_ascii_lowercase();
        snap.disks
            .iter()
            .filter(|d| {
                if self.hide_readonly_disks && d.is_read_only {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                d.name.to_ascii_lowercase().contains(&q)
                    || d.mount_point.to_ascii_lowercase().contains(&q)
                    || d.file_system
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
            })
            .collect()
    }

    /// Returns filtered network interfaces for the Network view.
    pub fn visible_networks(&self) -> Vec<&NetworkMetrics> {
        let Some(snap) = self.latest_snapshot() else {
            return Vec::new();
        };
        let q = self.network_filter.trim().to_ascii_lowercase();
        snap.networks
            .iter()
            .filter(|n| {
                if self.hide_loopback && n.is_loopback {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                n.interface_name.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    /// Returns the currently selected live process, or `None` if the selected instance terminated.
    pub fn selected_process(&self) -> Option<&ProcessEntry> {
        let list = self.visible_processes();
        if let Some(key) = &self.selected_process_key {
            if let Some(entry) = list
                .iter()
                .copied()
                .find(|p| ProcessInstanceKey::from_entry(p) == *key)
            {
                return Some(entry);
            }
            if self
                .aggregator
                .history
                .process_history(key)
                .is_some_and(|h| h.terminated)
            {
                return None;
            }
        }
        list.get(self.selected_process_idx).copied()
    }

    pub fn selected_process_history(&self) -> Option<&ProcessHistory> {
        if let Some(key) = &self.selected_process_key {
            if let Some(hist) = self.aggregator.history.process_history(key) {
                return Some(hist);
            }
        }
        if let Some(proc_entry) = self.selected_process() {
            let key = ProcessInstanceKey::from_entry(proc_entry);
            return self.aggregator.history.process_history(&key);
        }
        None
    }

    fn reconcile_selections(&mut self) {
        let (next_proc_idx, next_proc_key) = {
            let procs = self.visible_processes();
            if procs.is_empty() {
                (0, self.selected_process_key.clone())
            } else if let Some(target_key) = &self.selected_process_key {
                if let Some(new_idx) = procs
                    .iter()
                    .position(|p| ProcessInstanceKey::from_entry(p) == *target_key)
                {
                    (new_idx, Some(target_key.clone()))
                } else {
                    // Keep selected_process_key pinned so terminated history stays inspectable,
                    // while clamping table cursor cleanly.
                    (
                        self.selected_process_idx.min(procs.len() - 1),
                        Some(target_key.clone()),
                    )
                }
            } else {
                let idx = self.selected_process_idx.min(procs.len() - 1);
                let key = ProcessInstanceKey::from_entry(procs[idx]);
                (idx, Some(key))
            }
        };
        self.selected_process_idx = next_proc_idx;
        self.selected_process_key = next_proc_key;

        let disk_len = self.visible_disks().len();
        if disk_len == 0 {
            self.selected_disk_idx = 0;
        } else {
            self.selected_disk_idx = self.selected_disk_idx.min(disk_len - 1);
        }

        let net_len = self.visible_networks().len();
        if net_len == 0 {
            self.selected_network_idx = 0;
        } else {
            self.selected_network_idx = self.selected_network_idx.min(net_len - 1);
        }
    }

    fn sync_selected_process_key(&mut self) {
        let key = {
            let procs = self.visible_processes();
            procs
                .get(self.selected_process_idx)
                .copied()
                .map(ProcessInstanceKey::from_entry)
        };
        if let Some(key) = key {
            self.aggregator.history.pin_process(&key);
            self.selected_process_key = Some(key);
        }
    }

    /// Processes a terminal key event and returns any side-effect command for the runtime loop.
    pub fn handle_key_event(&mut self, key: KeyEvent) -> AppAction {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.should_quit = true;
            return AppAction::Quit;
        }

        match self.input_mode.clone() {
            InputMode::Help => {
                if matches!(
                    key.code,
                    KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter
                ) {
                    self.input_mode = InputMode::Normal;
                }
                AppAction::None
            }
            InputMode::ConfirmKill { pid, .. } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.input_mode = InputMode::Normal;
                    AppAction::TerminateProcess(pid)
                }
                _ => {
                    self.input_mode = InputMode::Normal;
                    self.set_status(format!("Cancelled termination for PID {pid}"), false);
                    AppAction::None
                }
            },
            InputMode::ExportPrompt => match key.code {
                KeyCode::Char('1') | KeyCode::Char('j') | KeyCode::Char('J') => {
                    self.input_mode = InputMode::Normal;
                    self.export_snapshot_interactive(ExportFormat::Json);
                    AppAction::None
                }
                KeyCode::Char('2') | KeyCode::Char('t') | KeyCode::Char('T') => {
                    self.input_mode = InputMode::Normal;
                    self.export_snapshot_interactive(ExportFormat::Text);
                    AppAction::None
                }
                KeyCode::Esc | KeyCode::Char('q') => {
                    self.input_mode = InputMode::Normal;
                    AppAction::None
                }
                _ => AppAction::None,
            },
            InputMode::ProcessSearch => {
                self.handle_text_input_key(key, InputTarget::ProcessSearch);
                AppAction::None
            }
            InputMode::DiskFilter => {
                self.handle_text_input_key(key, InputTarget::DiskFilter);
                AppAction::None
            }
            InputMode::NetworkFilter => {
                self.handle_text_input_key(key, InputTarget::NetworkFilter);
                AppAction::None
            }
            InputMode::Normal => self.handle_normal_key(key),
        }
    }

    fn handle_text_input_key(&mut self, key: KeyEvent, target: InputTarget) {
        let buf = match target {
            InputTarget::ProcessSearch => &mut self.process_search,
            InputTarget::DiskFilter => &mut self.disk_filter,
            InputTarget::NetworkFilter => &mut self.network_filter,
        };

        match key.code {
            KeyCode::Esc | KeyCode::Enter => {
                self.input_mode = InputMode::Normal;
            }
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                buf.clear();
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                buf.push(c);
            }
            _ => return,
        }

        if target == InputTarget::ProcessSearch {
            self.selected_process_idx = 0;
            self.selected_process_key = None;
        }
        self.reconcile_selections();
    }

    fn handle_normal_key(&mut self, key: KeyEvent) -> AppAction {
        match key.code {
            KeyCode::Char('q') => {
                self.should_quit = true;
                AppAction::Quit
            }
            KeyCode::Char('?') => {
                self.input_mode = InputMode::Help;
                AppAction::None
            }
            KeyCode::Char('1') => {
                self.active_view = AppView::Overview;
                AppAction::None
            }
            KeyCode::Char('2') => {
                self.active_view = AppView::Processes;
                AppAction::None
            }
            KeyCode::Char('3') => {
                self.active_view = AppView::Cpu;
                AppAction::None
            }
            KeyCode::Char('4') => {
                self.active_view = AppView::Memory;
                AppAction::None
            }
            KeyCode::Char('5') => {
                self.active_view = AppView::Disks;
                AppAction::None
            }
            KeyCode::Char('6') => {
                self.active_view = AppView::Network;
                AppAction::None
            }
            KeyCode::Tab | KeyCode::Right => {
                self.active_view = self.active_view.next();
                AppAction::None
            }
            KeyCode::BackTab | KeyCode::Left => {
                self.active_view = self.active_view.prev();
                AppAction::None
            }
            KeyCode::Char('r') => {
                self.set_status("Refreshing metrics...".to_string(), false);
                AppAction::RefreshNow
            }
            KeyCode::Char('w') => {
                self.time_window = self.time_window.next();
                self.set_status(format!("History window: {}", self.time_window.label()), false);
                AppAction::None
            }
            KeyCode::Char('e') => {
                if self.latest_snapshot().is_some() {
                    self.input_mode = InputMode::ExportPrompt;
                } else {
                    self.set_status("Waiting for first snapshot before export".to_string(), true);
                }
                AppAction::None
            }
            KeyCode::Char('/') => {
                match self.active_view {
                    AppView::Disks => self.input_mode = InputMode::DiskFilter,
                    AppView::Network => self.input_mode = InputMode::NetworkFilter,
                    _ => {
                        self.active_view = AppView::Processes;
                        self.input_mode = InputMode::ProcessSearch;
                    }
                }
                AppAction::None
            }
            KeyCode::Esc => {
                match self.active_view {
                    AppView::Processes if !self.process_search.is_empty() => {
                        self.process_search.clear();
                        self.reconcile_selections();
                    }
                    AppView::Disks if !self.disk_filter.is_empty() => {
                        self.disk_filter.clear();
                        self.reconcile_selections();
                    }
                    AppView::Network if !self.network_filter.is_empty() => {
                        self.network_filter.clear();
                        self.reconcile_selections();
                    }
                    _ => {}
                }
                AppAction::None
            }
            KeyCode::Char('s') => {
                if self.active_view != AppView::Processes {
                    self.active_view = AppView::Processes;
                }
                self.process_sort_col = self.process_sort_col.next();
                self.process_sort_order = self.process_sort_col.default_order();
                self.reconcile_selections();
                self.set_status(
                    format!(
                        "Sort: {} {}",
                        self.process_sort_col.label(),
                        self.process_sort_order.arrow()
                    ),
                    false,
                );
                AppAction::None
            }
            KeyCode::Char('S') | KeyCode::Char('o') => {
                if self.active_view == AppView::Processes {
                    self.process_sort_order = self.process_sort_order.toggle();
                    self.reconcile_selections();
                }
                AppAction::None
            }
            KeyCode::Char('f') => {
                if self.active_view == AppView::Processes {
                    self.process_status_filter = self.process_status_filter.next();
                    self.selected_process_idx = 0;
                    self.selected_process_key = None;
                    self.reconcile_selections();
                    self.set_status(
                        format!("Status filter: {}", self.process_status_filter.label()),
                        false,
                    );
                }
                AppAction::None
            }
            KeyCode::Char('v') => {
                if self.active_view == AppView::Disks {
                    self.hide_readonly_disks = !self.hide_readonly_disks;
                    self.reconcile_selections();
                }
                AppAction::None
            }
            KeyCode::Char('l') => {
                if self.active_view == AppView::Network {
                    self.hide_loopback = !self.hide_loopback;
                    self.reconcile_selections();
                }
                AppAction::None
            }
            KeyCode::Enter | KeyCode::Char('d') => {
                if self.active_view == AppView::Processes {
                    self.show_process_details = !self.show_process_details;
                }
                AppAction::None
            }
            KeyCode::Char('c') => {
                if self.active_view == AppView::Processes {
                    if let Some(entry) = self.selected_process() {
                        let pid = entry.pid;
                        self.set_status(format!("Copied PID {pid}"), false);
                        return AppAction::CopyToClipboard(pid.to_string());
                    }
                }
                AppAction::None
            }
            KeyCode::Char('x') | KeyCode::Char('K') => {
                if self.active_view == AppView::Processes {
                    if let Some(entry) = self.selected_process() {
                        self.input_mode = InputMode::ConfirmKill {
                            pid: entry.pid,
                            name: entry.name.clone(),
                        };
                    }
                }
                AppAction::None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.move_selection(1);
                AppAction::None
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.move_selection(-1);
                AppAction::None
            }
            KeyCode::PageDown => {
                self.move_selection(10);
                AppAction::None
            }
            KeyCode::PageUp => {
                self.move_selection(-10);
                AppAction::None
            }
            _ => AppAction::None,
        }
    }

    fn move_selection(&mut self, delta: isize) {
        match self.active_view {
            AppView::Processes => {
                let len = self.visible_processes().len();
                if len > 0 {
                    self.selected_process_idx = clamp_move(self.selected_process_idx, delta, len);
                    self.sync_selected_process_key();
                }
            }
            AppView::Disks => {
                let len = self.visible_disks().len();
                if len > 0 {
                    self.selected_disk_idx = clamp_move(self.selected_disk_idx, delta, len);
                }
            }
            AppView::Network => {
                let len = self.visible_networks().len();
                if len > 0 {
                    self.selected_network_idx = clamp_move(self.selected_network_idx, delta, len);
                }
            }
            _ => {}
        }
    }

    fn export_snapshot_interactive(&mut self, format: ExportFormat) {
        let Some(snapshot) = self.latest_snapshot().cloned() else {
            self.set_status("No snapshot available to export".to_string(), true);
            return;
        };

        let filename = default_export_filename(format, Utc::now());
        let path = PathBuf::from(&filename);
        let active = self.aggregator.alerts.active_alerts();
        let history = self.aggregator.alerts.history();

        match write_report_file(
            &snapshot,
            &active,
            &history,
            self.config.monitoring.max_processes,
            format,
            &path,
        ) {
            Ok(_) => self.set_status(format!("Exported report to {filename}"), false),
            Err(err) => self.set_status(err.to_string(), true),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputTarget {
    ProcessSearch,
    DiskFilter,
    NetworkFilter,
}

fn clamp_move(current: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let next = current as isize + delta;
    next.clamp(0, (len - 1) as isize) as usize
}
