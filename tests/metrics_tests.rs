use syspulse::collectors::cpu::normalize_cpu_frequency_mhz;
use syspulse::collectors::disks::aggregate_disk_usage_percent;
use syspulse::collectors::memory::{compute_ratio_percent, reconcile_available_memory};
use syspulse::collectors::network::{aggregate_rates, calculate_transfer_rate};
use syspulse::collectors::{
    bytes_per_sec_to_mbps, DiskKindSummary, DiskMetrics, NetworkMetrics, SystemCollector,
};
use syspulse::export::{render_report_string, ExportFormat};

#[test]
fn transfer_rate_calculates_positive_delta_and_handles_resets() {
    // 10 MB over 2 seconds = 5 MB/s
    let rate = calculate_transfer_rate(1_000_000, 11_000_000, 2.0);
    assert!((rate - 5_000_000.0).abs() < 1e-6);

    // Counter reset (current < previous) must never produce negative or wrapped huge rate
    let reset_rate = calculate_transfer_rate(50_000_000, 1_200, 1.0);
    assert_eq!(reset_rate, 0.0);

    // Non-positive or NaN elapsed interval returns 0.0
    assert_eq!(calculate_transfer_rate(100, 200, 0.0), 0.0);
    assert_eq!(calculate_transfer_rate(100, 200, -1.0), 0.0);
    assert_eq!(calculate_transfer_rate(100, 200, f64::NAN), 0.0);
}

#[test]
fn aggregate_rates_prefers_non_loopback_and_falls_back_cleanly() {
    let ifaces = vec![
        NetworkMetrics {
            interface_name: "lo0".to_string(),
            total_rx_bytes: 1000,
            total_tx_bytes: 1000,
            total_rx_packets: 10,
            total_tx_packets: 10,
            total_rx_errors: 0,
            total_tx_errors: 0,
            rx_bytes_per_sec: 5000.0,
            tx_bytes_per_sec: 5000.0,
            is_loopback: true,
            mtu: Some(16384),
        },
        NetworkMetrics {
            interface_name: "en0".to_string(),
            total_rx_bytes: 2000,
            total_tx_bytes: 1000,
            total_rx_packets: 20,
            total_tx_packets: 10,
            total_rx_errors: 0,
            total_tx_errors: 0,
            rx_bytes_per_sec: 1200.0,
            tx_bytes_per_sec: 300.0,
            is_loopback: false,
            mtu: Some(1500),
        },
    ];

    let (rx, tx) = aggregate_rates(&ifaces);
    assert!((rx - 1200.0).abs() < 1e-6);
    assert!((tx - 300.0).abs() < 1e-6);

    let only_lo = vec![ifaces[0].clone()];
    let (rx_lo, tx_lo) = aggregate_rates(&only_lo);
    assert!((rx_lo - 5000.0).abs() < 1e-6);
    assert!((tx_lo - 5000.0).abs() < 1e-6);
}

#[test]
fn ratio_and_mbps_conversions_handle_edge_cases() {
    assert_eq!(compute_ratio_percent(50, 0), 0.0);
    assert!((compute_ratio_percent(250, 1000) - 25.0).abs() < 1e-6);
    assert_eq!(compute_ratio_percent(1500, 1000), 100.0);

    assert_eq!(normalize_cpu_frequency_mhz(0), None);
    assert_eq!(normalize_cpu_frequency_mhz(4), None);
    assert_eq!(normalize_cpu_frequency_mhz(3200), Some(3200));

    // When OS memory compression underflows raw_available to 0 while free > 0, recover non-zero available
    assert_eq!(
        reconcile_available_memory(16_000, 11_500, 0, 800),
        4_500
    );
    assert_eq!(
        reconcile_available_memory(16_000, 10_000, 5_500, 800),
        5_500
    );

    // 125_000 bytes/sec = 1.0 Mbps
    assert!((bytes_per_sec_to_mbps(125_000.0) - 1.0).abs() < 1e-6);
    assert_eq!(bytes_per_sec_to_mbps(-50.0), 0.0);
    assert_eq!(bytes_per_sec_to_mbps(f64::NAN), 0.0);
}

#[test]
fn aggregate_disk_usage_deduplicates_apfs_container_volumes() {
    let disks = vec![
        DiskMetrics {
            name: "Macintosh HD".to_string(),
            mount_point: "/".to_string(),
            file_system: Some("apfs".to_string()),
            kind: DiskKindSummary::Ssd,
            total_bytes: 500_000_000_000,
            used_bytes: 300_000_000_000,
            available_bytes: 200_000_000_000,
            usage_percent: 60.0,
            is_removable: false,
            is_read_only: false,
        },
        DiskMetrics {
            name: "Data".to_string(),
            mount_point: "/System/Volumes/Data".to_string(),
            file_system: Some("apfs".to_string()),
            kind: DiskKindSummary::Ssd,
            total_bytes: 500_000_000_000,
            used_bytes: 300_000_000_000,
            available_bytes: 200_000_000_000,
            usage_percent: 60.0,
            is_removable: false,
            is_read_only: false,
        },
        DiskMetrics {
            name: "External".to_string(),
            mount_point: "/Volumes/USB".to_string(),
            file_system: Some("exfat".to_string()),
            kind: DiskKindSummary::Hdd,
            total_bytes: 500_000_000_000,
            used_bytes: 100_000_000_000,
            available_bytes: 400_000_000_000,
            usage_percent: 20.0,
            is_removable: true,
            is_read_only: false,
        },
    ];

    // Total unique capacity = 1 TB, total used = 400 GB -> 40.0%
    let agg = aggregate_disk_usage_percent(&disks);
    assert!((agg - 40.0).abs() < 1e-6);
}

#[test]
fn live_system_collector_and_reports_produce_real_valid_metrics() {
    let mut collector = SystemCollector::new();
    collector.ensure_warmup();
    let snap = collector.collect_snapshot(25);

    assert!(!snap.host.hostname.is_empty());
    assert!(snap.host.logical_cores >= 1);
    assert!(snap.memory.total_bytes > 0);
    assert!(snap.cpu.overall_usage_percent >= 0.0 && snap.cpu.overall_usage_percent <= 100.0);
    assert!(snap.total_process_count > 0);
    assert!(!snap.processes.is_empty());

    let json_str = render_report_string(&snap, &[], &[], 15, ExportFormat::Json)
        .expect("json report should serialize");
    let parsed: serde_json::Value =
        serde_json::from_str(&json_str).expect("json report should parse");
    assert_eq!(parsed["tool"], "SysPulse");
    assert!(parsed["processes"].as_array().unwrap().len() <= 15);

    let text_str = render_report_string(&snap, &[], &[], 15, ExportFormat::Text)
        .expect("text report should render");
    assert!(text_str.contains("[SYSTEM]"));
    assert!(text_str.contains("[MEMORY]"));
    assert!(text_str.contains("[TOP PROCESSES]"));
}
