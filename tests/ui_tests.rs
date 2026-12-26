use chrono::Utc;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

use syspulse::app::{AppState, AppView, InputMode};
use syspulse::collectors::{
    CoreMetric, CpuMetrics, DiskKindSummary, DiskMetrics, HostInfo, MemoryMetrics, NetworkMetrics,
    ProcessEntry, ProcessStatusKind, SystemSnapshot,
};
use syspulse::config::Config;
use syspulse::events::CollectorEvent;
use syspulse::ui;

fn rich_snapshot() -> SystemSnapshot {
    SystemSnapshot {
        collected_at: Utc::now(),
        host: HostInfo {
            hostname: "render-test".to_string(),
            os_name: "macOS".to_string(),
            os_version: "15.0".to_string(),
            kernel_version: "24.0".to_string(),
            architecture: "aarch64".to_string(),
            uptime_seconds: 5400,
            cpu_brand: "Apple M3 Pro".to_string(),
            physical_cores: Some(12),
            logical_cores: 12,
        },
        cpu: CpuMetrics {
            overall_usage_percent: 48.2,
            cores: (0..8)
                .map(|i| CoreMetric {
                    name: format!("Core {i}"),
                    usage_percent: 20.0 + i as f64 * 8.0,
                    frequency_mhz: None,
                })
                .collect(),
            frequency_mhz: None,
            temperature_celsius: None,
            load_avg_1m: 2.1,
            load_avg_5m: 1.8,
            load_avg_15m: 1.4,
        },
        memory: MemoryMetrics {
            total_bytes: 16 * 1024 * 1024 * 1024,
            used_bytes: 11 * 1024 * 1024 * 1024,
            available_bytes: 5 * 1024 * 1024 * 1024,
            free_bytes: Some(1024 * 1024 * 1024),
            usage_percent: 68.75,
            swap_total_bytes: 4 * 1024 * 1024 * 1024,
            swap_used_bytes: 512 * 1024 * 1024,
            swap_available_bytes: 3584 * 1024 * 1024,
            swap_usage_percent: 12.5,
        },
        disks: vec![DiskMetrics {
            name: "Macintosh HD".to_string(),
            mount_point: "/".to_string(),
            file_system: Some("apfs".to_string()),
            kind: DiskKindSummary::Ssd,
            total_bytes: 500_000_000_000,
            used_bytes: 310_000_000_000,
            available_bytes: 190_000_000_000,
            usage_percent: 62.0,
            is_removable: false,
            is_read_only: false,
        }],
        networks: vec![NetworkMetrics {
            interface_name: "en0".to_string(),
            total_rx_bytes: 12_000_000_000,
            total_tx_bytes: 4_000_000_000,
            total_rx_packets: 900_000,
            total_tx_packets: 500_000,
            total_rx_errors: 0,
            total_tx_errors: 0,
            rx_bytes_per_sec: 2_400_000.0,
            tx_bytes_per_sec: 800_000.0,
            is_loopback: false,
            mtu: Some(1500),
        }],
        total_process_count: 2,
        processes: vec![
            ProcessEntry {
                pid: 1024,
                name: "Chrome".to_string(),
                exe_path: Some("/Applications/Chrome.app".to_string()),
                cpu_usage_percent: 18.4,
                memory_bytes: 1_200_000_000,
                virtual_memory_bytes: 2_400_000_000,
                disk_read_bytes: Some(4096),
                disk_written_bytes: Some(1024),
                total_disk_read_bytes: Some(40960),
                total_disk_written_bytes: Some(10240),
                status: ProcessStatusKind::Running,
                start_time_epoch: 1_700_000_000,
                run_time_seconds: 300,
                parent_pid: Some(1),
                thread_count: None,
            },
            ProcessEntry {
                pid: 2048,
                name: "rustc".to_string(),
                exe_path: None,
                cpu_usage_percent: 40.0,
                memory_bytes: 500_000_000,
                virtual_memory_bytes: 900_000_000,
                disk_read_bytes: None,
                disk_written_bytes: None,
                total_disk_read_bytes: None,
                total_disk_written_bytes: None,
                status: ProcessStatusKind::Running,
                start_time_epoch: 1_700_000_100,
                run_time_seconds: 15,
                parent_pid: Some(1024),
                thread_count: None,
            },
        ],
        total_rx_bytes_per_sec: 2_400_000.0,
        total_tx_bytes_per_sec: 800_000.0,
    }
}

fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

#[test]
fn all_six_views_and_modals_render_cleanly_across_terminal_sizes() {
    let mut state = AppState::new(Config::default());
    state.apply_collector_event(CollectorEvent::Snapshot(Box::new(rich_snapshot())));

    for (width, height) in [(120_u16, 40_u16), (80, 24), (36, 12), (18, 6)] {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();

        for view in AppView::ALL {
            state.active_view = view;
            terminal.draw(|f| ui::draw(f, &state)).unwrap();
        }
    }

    // Verify specific content renders in standard size
    let mut terminal = Terminal::new(TestBackend::new(110, 32)).unwrap();
    state.active_view = AppView::Overview;
    terminal.draw(|f| ui::draw(f, &state)).unwrap();
    let text = buffer_text(&terminal);
    assert!(text.contains("render-test"));
    assert!(text.contains("Apple M3 Pro"));

    // Verify Help and ConfirmKill modals render cleanly
    state.input_mode = InputMode::Help;
    terminal.draw(|f| ui::draw(f, &state)).unwrap();
    assert!(buffer_text(&terminal).contains("SysPulse Keyboard Controls"));

    state.input_mode = InputMode::ConfirmKill {
        pid: 2048,
        name: "rustc".to_string(),
    };
    terminal.draw(|f| ui::draw(f, &state)).unwrap();
    assert!(buffer_text(&terminal).contains("Confirm Process Termination"));
}

#[test]
fn terminated_selected_process_shows_terminated_history_until_user_moves() {
    let mut state = AppState::new(Config::default());
    let mut snap1 = rich_snapshot();
    state.apply_collector_event(CollectorEvent::Snapshot(Box::new(snap1.clone())));

    // Switch to Processes view and select PID 2048 (row 0 since CPU=40% > 18.4%)
    state.handle_key_event(KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE));
    assert_eq!(state.selected_process().unwrap().pid, 2048);

    // PID 2048 terminates in next snapshot
    snap1.processes.retain(|p| p.pid != 2048);
    snap1.total_process_count = 1;
    state.apply_collector_event(CollectorEvent::Snapshot(Box::new(snap1)));

    assert!(state.selected_process().is_none());
    let hist = state
        .selected_process_history()
        .expect("terminated process history must stay inspectable");
    assert!(hist.terminated);
    assert_eq!(hist.key.pid, 2048);

    let mut terminal = Terminal::new(TestBackend::new(110, 32)).unwrap();
    terminal.draw(|f| ui::draw(f, &state)).unwrap();
    let rendered = buffer_text(&terminal);
    assert!(rendered.contains("[TERMINATED]"));
    assert!(rendered.contains("rustc"));
}
