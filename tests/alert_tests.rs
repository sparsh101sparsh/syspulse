use chrono::{Duration, Utc};

use syspulse::alerts::{AlertEngine, AlertEventKind, AlertKey};
use syspulse::collectors::{
    CpuMetrics, DiskKindSummary, DiskMetrics, HostInfo, MemoryMetrics, SystemSnapshot,
};
use syspulse::config::AlertConfig;

fn snapshot_with_metrics(
    cpu: f64,
    mem: f64,
    rx_bps: f64,
    tx_bps: f64,
    disks: Vec<DiskMetrics>,
) -> SystemSnapshot {
    SystemSnapshot {
        collected_at: Utc::now(),
        host: HostInfo {
            hostname: "alert-host".to_string(),
            os_name: "Linux".to_string(),
            os_version: "6.8".to_string(),
            kernel_version: "6.8".to_string(),
            architecture: "x86_64".to_string(),
            uptime_seconds: 100,
            cpu_brand: "Test".to_string(),
            physical_cores: Some(2),
            logical_cores: 4,
        },
        cpu: CpuMetrics {
            overall_usage_percent: cpu,
            cores: vec![],
            frequency_mhz: None,
            temperature_celsius: None,
            load_avg_1m: 0.5,
            load_avg_5m: 0.4,
            load_avg_15m: 0.3,
        },
        memory: MemoryMetrics {
            total_bytes: 16_000_000_000,
            used_bytes: ((16_000_000_000_f64) * (mem / 100.0)) as u64,
            available_bytes: 1_000_000_000,
            free_bytes: Some(500_000_000),
            usage_percent: mem,
            swap_total_bytes: 0,
            swap_used_bytes: 0,
            swap_available_bytes: 0,
            swap_usage_percent: 0.0,
        },
        disks,
        networks: vec![],
        processes: vec![],
        total_process_count: 0,
        total_rx_bytes_per_sec: rx_bps,
        total_tx_bytes_per_sec: tx_bps,
    }
}

fn disk(mount: &str, usage_pct: f64, read_only: bool) -> DiskMetrics {
    DiskMetrics {
        name: mount.to_string(),
        mount_point: mount.to_string(),
        file_system: Some("ext4".to_string()),
        kind: DiskKindSummary::Ssd,
        total_bytes: 100_000,
        used_bytes: (usage_pct * 1000.0) as u64,
        available_bytes: ((100.0 - usage_pct) * 1000.0) as u64,
        usage_percent: usage_pct,
        is_removable: false,
        is_read_only: read_only,
    }
}

#[test]
fn alert_triggers_once_updates_value_and_clears_on_recovery() {
    let mut engine = AlertEngine::new(AlertConfig {
        cpu_threshold: 85.0,
        memory_threshold: 90.0,
        disk_threshold: 90.0,
        network_threshold_mbps: 100.0,
    });

    // Normal baseline -> no alerts
    let ev0 = engine.evaluate(&snapshot_with_metrics(40.0, 50.0, 0.0, 0.0, vec![]));
    assert!(ev0.is_empty());
    assert!(engine.active_alerts().is_empty());

    // Breach memory threshold -> triggers 1 event
    let ev1 = engine.evaluate(&snapshot_with_metrics(40.0, 93.2, 0.0, 0.0, vec![]));
    assert_eq!(ev1.len(), 1);
    assert_eq!(ev1[0].key, AlertKey::Memory);
    assert_eq!(ev1[0].event, AlertEventKind::Triggered);
    assert!(engine.is_active(&AlertKey::Memory));

    // Repeated breach on next refresh -> NO duplicate notification in history
    let ev2 = engine.evaluate(&snapshot_with_metrics(40.0, 95.0, 0.0, 0.0, vec![]));
    assert!(ev2.is_empty());
    assert_eq!(engine.active_alerts()[0].peak_value, 95.0);
    assert_eq!(engine.history().len(), 1);

    // Drops below threshold -> emits 1 Cleared event
    let mut recovered = snapshot_with_metrics(40.0, 82.0, 0.0, 0.0, vec![]);
    recovered.collected_at = Utc::now() + Duration::seconds(2);
    let ev3 = engine.evaluate(&recovered);
    assert_eq!(ev3.len(), 1);
    assert_eq!(ev3[0].event, AlertEventKind::Cleared);
    assert!(!engine.is_active(&AlertKey::Memory));
    assert_eq!(engine.history().len(), 2);
}

#[test]
fn disk_and_network_alerts_handle_readonly_and_unmount() {
    let mut engine = AlertEngine::new(AlertConfig {
        cpu_threshold: 85.0,
        memory_threshold: 90.0,
        disk_threshold: 90.0,
        network_threshold_mbps: 10.0,
    });

    // Read-only 100% disk should be ignored; writable /data at 95% triggers;
    // 2_000_000 B/s = 16 Mbps > 10 Mbps triggers Network.
    let disks = vec![disk("/iso", 100.0, true), disk("/data", 95.0, false)];
    let ev1 = engine.evaluate(&snapshot_with_metrics(
        10.0,
        20.0,
        1_500_000.0,
        500_000.0,
        disks,
    ));

    assert_eq!(ev1.len(), 2);
    assert!(engine.is_active(&AlertKey::Disk {
        mount_point: "/data".to_string()
    }));
    assert!(engine.is_active(&AlertKey::Network));
    assert!(!engine.is_active(&AlertKey::Disk {
        mount_point: "/iso".to_string()
    }));

    // Unmount /data and drop network rate -> both alerts clear
    let ev2 = engine.evaluate(&snapshot_with_metrics(10.0, 20.0, 100.0, 100.0, vec![]));
    assert_eq!(ev2.len(), 2);
    assert!(engine.active_alerts().is_empty());
}
