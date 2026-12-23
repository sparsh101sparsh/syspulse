use chrono::{DateTime, Duration, Utc};

use syspulse::collectors::{
    CpuMetrics, HostInfo, MemoryMetrics, ProcessEntry, ProcessStatusKind, SystemSnapshot,
};
use syspulse::metrics::history::{HistoryEngine, ProcessInstanceKey, RingBuffer, TimeWindow};
use syspulse::metrics::statistics::compute_stats;

fn make_snapshot(
    ts: DateTime<Utc>,
    cpu: f64,
    mem: f64,
    rx: f64,
    tx: f64,
    processes: Vec<ProcessEntry>,
) -> SystemSnapshot {
    SystemSnapshot {
        collected_at: ts,
        host: HostInfo {
            hostname: "test-host".to_string(),
            os_name: "macOS".to_string(),
            os_version: "15.0".to_string(),
            kernel_version: "24.0".to_string(),
            architecture: "aarch64".to_string(),
            uptime_seconds: 1200,
            cpu_brand: "Test CPU".to_string(),
            physical_cores: Some(4),
            logical_cores: 4,
        },
        cpu: CpuMetrics {
            overall_usage_percent: cpu,
            cores: vec![],
            frequency_mhz: None,
            temperature_celsius: None,
            load_avg_1m: 1.0,
            load_avg_5m: 0.8,
            load_avg_15m: 0.5,
        },
        memory: MemoryMetrics {
            total_bytes: 16_000_000_000,
            used_bytes: ((16_000_000_000_f64) * (mem / 100.0)) as u64,
            available_bytes: 4_000_000_000,
            free_bytes: Some(1_000_000_000),
            usage_percent: mem,
            swap_total_bytes: 2_000_000_000,
            swap_used_bytes: 200_000_000,
            swap_available_bytes: 1_800_000_000,
            swap_usage_percent: 10.0,
        },
        disks: vec![],
        networks: vec![],
        total_process_count: processes.len(),
        processes,
        total_rx_bytes_per_sec: rx,
        total_tx_bytes_per_sec: tx,
    }
}

fn make_proc(pid: u32, start_time: u64, name: &str, cpu: f64, mem: u64) -> ProcessEntry {
    ProcessEntry {
        pid,
        name: name.to_string(),
        exe_path: Some(format!("/usr/bin/{name}")),
        cpu_usage_percent: cpu,
        memory_bytes: mem,
        virtual_memory_bytes: mem * 2,
        disk_read_bytes: None,
        disk_written_bytes: None,
        total_disk_read_bytes: None,
        total_disk_written_bytes: None,
        status: ProcessStatusKind::Running,
        start_time_epoch: start_time,
        run_time_seconds: 10,
        parent_pid: Some(1),
        thread_count: None,
    }
}

#[test]
fn ring_buffer_enforces_bounded_fifo_eviction() {
    let mut ring = RingBuffer::new(3);
    ring.push(10);
    ring.push(20);
    ring.push(30);
    ring.push(40);
    ring.push(50);

    assert_eq!(ring.len(), 3);
    let items: Vec<i32> = ring.iter().copied().collect();
    assert_eq!(items, vec![30, 40, 50]);
    assert_eq!(ring.latest(), Some(&50));
}

#[test]
fn statistics_computes_min_max_avg_and_ignores_non_finite() {
    assert!(compute_stats(std::iter::empty()).is_none());
    assert!(compute_stats([f64::NAN, f64::INFINITY]).is_none());

    let stats = compute_stats([10.0, f64::NAN, 30.0, 20.0]).unwrap();
    assert_eq!(stats.min, 10.0);
    assert_eq!(stats.max, 30.0);
    assert!((stats.avg - 20.0).abs() < 1e-6);
    assert_eq!(stats.latest, 20.0);
    assert_eq!(stats.count, 3);
}

#[test]
fn history_engine_filters_by_time_window_and_tracks_peaks() {
    let mut engine = HistoryEngine::new(100);
    let base = Utc::now() - Duration::seconds(120);

    // Samples at t=0s (120s ago), t=75s (45s ago), t=100s (20s ago), t=120s (now)
    engine.record_snapshot(&make_snapshot(base, 95.0, 40.0, 100.0, 50.0, vec![]));
    engine.record_snapshot(&make_snapshot(
        base + Duration::seconds(75),
        30.0,
        50.0,
        200.0,
        100.0,
        vec![],
    ));
    engine.record_snapshot(&make_snapshot(
        base + Duration::seconds(100),
        10.0,
        60.0,
        300.0,
        150.0,
        vec![],
    ));
    engine.record_snapshot(&make_snapshot(
        base + Duration::seconds(120),
        20.0,
        70.0,
        400.0,
        200.0,
        vec![],
    ));

    let sec30 = engine.cpu_stats(TimeWindow::Sec30).unwrap();
    assert_eq!(sec30.count, 2);
    assert!((sec30.avg - 15.0).abs() < 1e-6);

    let min1 = engine.cpu_stats(TimeWindow::Min1).unwrap();
    assert_eq!(min1.count, 3);
    assert!((min1.avg - 20.0).abs() < 1e-6);

    let all = engine.cpu_stats(TimeWindow::All).unwrap();
    assert_eq!(all.count, 4);
    assert_eq!(all.max, 95.0);
    assert_eq!(engine.peaks().cpu_percent, 95.0);
}

#[test]
fn process_history_handles_termination_and_pid_reuse_cleanly() {
    let mut engine = HistoryEngine::new(50);
    let t0 = Utc::now();

    let worker_1 = make_proc(4242, 1_700_000_100, "worker", 15.0, 10_000);
    let worker_key = ProcessInstanceKey::from_entry(&worker_1);

    engine.record_snapshot(&make_snapshot(t0, 15.0, 50.0, 0.0, 0.0, vec![worker_1.clone()]));
    engine.record_snapshot(&make_snapshot(
        t0 + Duration::seconds(1),
        25.0,
        50.0,
        0.0,
        0.0,
        vec![make_proc(4242, 1_700_000_100, "worker", 25.0, 12_000)],
    ));

    // Process exits, then PID 4242 is reused by a completely different process with a new start_time
    let reused_proc = make_proc(4242, 1_700_000_500, "nginx", 5.0, 50_000);
    let reused_key = ProcessInstanceKey::from_entry(&reused_proc);
    assert_ne!(worker_key, reused_key);

    engine.record_snapshot(&make_snapshot(
        t0 + Duration::seconds(2),
        5.0,
        50.0,
        0.0,
        0.0,
        vec![reused_proc],
    ));

    let old_hist = engine
        .process_history(&worker_key)
        .expect("terminated worker history should remain preserved");
    assert!(old_hist.terminated);
    assert_eq!(old_hist.name, "worker");
    assert_eq!(old_hist.samples.len(), 2);

    let new_hist = engine
        .process_history(&reused_key)
        .expect("new process reusing PID should have fresh history");
    assert!(!new_hist.terminated);
    assert_eq!(new_hist.name, "nginx");
    assert_eq!(new_hist.samples.len(), 1);
}
