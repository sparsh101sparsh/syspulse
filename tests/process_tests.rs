use chrono::Utc;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use syspulse::app::{AppAction, AppState, AppView, InputMode};
use syspulse::collectors::processes::{
    filter_and_sort_processes, ProcessSortColumn, ProcessStatusFilter, SortOrder,
};
use syspulse::collectors::{
    CpuMetrics, HostInfo, MemoryMetrics, ProcessEntry, ProcessStatusKind, SystemSnapshot,
};
use syspulse::config::Config;
use syspulse::events::CollectorEvent;

fn proc_item(
    pid: u32,
    name: &str,
    cpu: f64,
    mem: u64,
    disk_rw: u64,
    status: ProcessStatusKind,
) -> ProcessEntry {
    ProcessEntry {
        pid,
        name: name.to_string(),
        exe_path: Some(format!("/Applications/{name}")),
        cpu_usage_percent: cpu,
        memory_bytes: mem,
        virtual_memory_bytes: mem * 2,
        disk_read_bytes: Some(disk_rw),
        disk_written_bytes: Some(0),
        total_disk_read_bytes: Some(disk_rw),
        total_disk_written_bytes: Some(0),
        status,
        start_time_epoch: 1_700_000_000 + pid as u64,
        run_time_seconds: 120,
        parent_pid: Some(1),
        thread_count: None,
    }
}

fn sample_snapshot(procs: Vec<ProcessEntry>) -> SystemSnapshot {
    SystemSnapshot {
        collected_at: Utc::now(),
        host: HostInfo {
            hostname: "proc-host".to_string(),
            os_name: "macOS".to_string(),
            os_version: "15.0".to_string(),
            kernel_version: "24.0".to_string(),
            architecture: "aarch64".to_string(),
            uptime_seconds: 1000,
            cpu_brand: "Apple M3".to_string(),
            physical_cores: Some(8),
            logical_cores: 8,
        },
        cpu: CpuMetrics {
            overall_usage_percent: 25.0,
            cores: vec![],
            frequency_mhz: None,
            temperature_celsius: None,
            load_avg_1m: 1.0,
            load_avg_5m: 1.0,
            load_avg_15m: 1.0,
        },
        memory: MemoryMetrics {
            total_bytes: 16_000_000_000,
            used_bytes: 8_000_000_000,
            available_bytes: 8_000_000_000,
            free_bytes: Some(2_000_000_000),
            usage_percent: 50.0,
            swap_total_bytes: 0,
            swap_used_bytes: 0,
            swap_available_bytes: 0,
            swap_usage_percent: 0.0,
        },
        disks: vec![],
        networks: vec![],
        total_process_count: procs.len(),
        processes: procs,
        total_rx_bytes_per_sec: 0.0,
        total_tx_bytes_per_sec: 0.0,
    }
}

#[test]
fn process_sorting_and_case_insensitive_search() {
    let procs = vec![
        proc_item(1024, "Google Chrome", 18.4, 1_200_000, 100, ProcessStatusKind::Running),
        proc_item(2048, "Code", 12.1, 850_000, 5000, ProcessStatusKind::Sleeping),
        proc_item(4096, "Terminal", 2.4, 120_000, 0, ProcessStatusKind::Idle),
        proc_item(5120, "chrome-helper", 0.2, 450_000, 20, ProcessStatusKind::Sleeping),
    ];

    // Case-insensitive search finds both Chrome entries even with limit=2
    let searched = filter_and_sort_processes(
        &procs,
        "CHROME",
        ProcessStatusFilter::All,
        ProcessSortColumn::Cpu,
        SortOrder::Descending,
        2,
    );
    assert_eq!(searched.len(), 2);
    assert_eq!(searched[0].pid, 1024);
    assert_eq!(searched[1].pid, 5120);

    // Search by PID substring
    let by_pid = filter_and_sort_processes(
        &procs,
        "409",
        ProcessStatusFilter::All,
        ProcessSortColumn::Pid,
        SortOrder::Ascending,
        10,
    );
    assert_eq!(by_pid.len(), 1);
    assert_eq!(by_pid[0].name, "Terminal");

    // Sort by Disk descending
    let by_disk = filter_and_sort_processes(
        &procs,
        "",
        ProcessStatusFilter::All,
        ProcessSortColumn::Disk,
        SortOrder::Descending,
        10,
    );
    assert_eq!(by_disk[0].pid, 2048);

    // Status filter
    let idle_only = filter_and_sort_processes(
        &procs,
        "",
        ProcessStatusFilter::Idle,
        ProcessSortColumn::Name,
        SortOrder::Ascending,
        10,
    );
    assert_eq!(idle_only.len(), 1);
    assert_eq!(idle_only[0].pid, 4096);
}

#[test]
fn app_state_tracks_selected_process_identity_across_reorders_and_confirms_kill() {
    let mut state = AppState::new(Config::default());
    let p1 = proc_item(100, "alpha", 50.0, 1000, 0, ProcessStatusKind::Running);
    let p2 = proc_item(200, "beta", 10.0, 2000, 0, ProcessStatusKind::Running);
    state.apply_collector_event(CollectorEvent::Snapshot(Box::new(sample_snapshot(vec![p1, p2]))));

    // Switch to Processes view and move cursor to "beta" (row 1)
    state.handle_key_event(KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE));
    assert_eq!(state.active_view, AppView::Processes);
    state.handle_key_event(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    assert_eq!(state.selected_process().unwrap().pid, 200);

    // Now beta spikes above alpha in CPU on the next tick -> selection must follow beta to row 0
    let p1_next = proc_item(100, "alpha", 5.0, 1000, 0, ProcessStatusKind::Running);
    let p2_next = proc_item(200, "beta", 80.0, 2000, 0, ProcessStatusKind::Running);
    state.apply_collector_event(CollectorEvent::Snapshot(Box::new(sample_snapshot(vec![
        p1_next, p2_next,
    ]))));
    assert_eq!(state.selected_process_idx, 0);
    assert_eq!(state.selected_process().unwrap().pid, 200);

    // Pressing 'x' opens confirmation dialog, pressing 'n' cancels, pressing 'x' + 'y' confirms
    state.handle_key_event(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
    assert!(matches!(
        state.input_mode,
        InputMode::ConfirmKill { pid: 200, .. }
    ));
    let cancel_action = state.handle_key_event(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
    assert_eq!(cancel_action, AppAction::None);
    assert_eq!(state.input_mode, InputMode::Normal);

    state.handle_key_event(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
    let confirm_action =
        state.handle_key_event(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
    assert_eq!(confirm_action, AppAction::TerminateProcess(200));
}
