use chrono::Utc;
use criterion::{black_box, criterion_group, criterion_main, Criterion};

use syspulse::alerts::AlertEngine;
use syspulse::collectors::processes::{
    filter_and_sort_processes, ProcessSortColumn, ProcessStatusFilter, SortOrder,
};
use syspulse::collectors::{
    CpuMetrics, HostInfo, MemoryMetrics, ProcessEntry, ProcessStatusKind, SystemSnapshot,
};
use syspulse::config::AlertConfig;
use syspulse::metrics::history::{HistoryEngine, RingBuffer};

fn build_synthetic_processes(count: usize) -> Vec<ProcessEntry> {
    (0..count)
        .map(|i| ProcessEntry {
            pid: 1000 + i as u32,
            name: format!("worker-service-{}", i % 25),
            exe_path: Some(format!("/usr/local/bin/worker-{}", i % 25)),
            cpu_usage_percent: (i % 100) as f64 * 0.75,
            memory_bytes: (i as u64 + 1) * 1_048_576,
            virtual_memory_bytes: (i as u64 + 1) * 2_097_152,
            disk_read_bytes: Some((i as u64) * 4096),
            disk_written_bytes: Some((i as u64) * 2048),
            total_disk_read_bytes: Some((i as u64) * 8192),
            total_disk_written_bytes: Some((i as u64) * 4096),
            status: ProcessStatusKind::Sleeping,
            start_time_epoch: 1_700_000_000 + i as u64,
            run_time_seconds: 500,
            parent_pid: Some(1),
            thread_count: None,
        })
        .collect()
}

fn build_synthetic_snapshot(procs: Vec<ProcessEntry>) -> SystemSnapshot {
    SystemSnapshot {
        collected_at: Utc::now(),
        host: HostInfo {
            hostname: "bench-host".to_string(),
            os_name: "macOS".to_string(),
            os_version: "15.0".to_string(),
            kernel_version: "24.0".to_string(),
            architecture: "aarch64".to_string(),
            uptime_seconds: 3600,
            cpu_brand: "Bench CPU".to_string(),
            physical_cores: Some(8),
            logical_cores: 8,
        },
        cpu: CpuMetrics {
            overall_usage_percent: 42.5,
            cores: vec![],
            frequency_mhz: None,
            temperature_celsius: None,
            load_avg_1m: 1.5,
            load_avg_5m: 1.2,
            load_avg_15m: 1.0,
        },
        memory: MemoryMetrics {
            total_bytes: 16_000_000_000,
            used_bytes: 9_600_000_000,
            available_bytes: 6_400_000_000,
            free_bytes: Some(2_000_000_000),
            usage_percent: 60.0,
            swap_total_bytes: 4_000_000_000,
            swap_used_bytes: 400_000_000,
            swap_available_bytes: 3_600_000_000,
            swap_usage_percent: 10.0,
        },
        disks: vec![],
        networks: vec![],
        total_process_count: procs.len(),
        processes: procs,
        total_rx_bytes_per_sec: 1_500_000.0,
        total_tx_bytes_per_sec: 500_000.0,
    }
}

fn bench_process_filter_and_sort(c: &mut Criterion) {
    let procs = build_synthetic_processes(500);
    c.bench_function("filter_and_sort_500_processes", |b| {
        b.iter(|| {
            let out = filter_and_sort_processes(
                black_box(&procs),
                black_box("worker"),
                ProcessStatusFilter::All,
                ProcessSortColumn::Cpu,
                SortOrder::Descending,
                100,
            );
            black_box(out.len());
        });
    });
}

fn bench_history_ring_and_ingest(c: &mut Criterion) {
    c.bench_function("ring_buffer_push_1000", |b| {
        b.iter(|| {
            let mut ring = RingBuffer::new(300);
            for i in 0..1000 {
                ring.push(black_box(i as f64));
            }
            black_box(ring.len());
        });
    });

    let snap = build_synthetic_snapshot(build_synthetic_processes(300));
    let mut engine = HistoryEngine::new(300);
    c.bench_function("history_record_snapshot_300_procs", |b| {
        b.iter(|| {
            engine.record_snapshot(black_box(&snap));
        });
    });
}

fn bench_alert_evaluation(c: &mut Criterion) {
    let snap = build_synthetic_snapshot(Vec::new());
    let mut engine = AlertEngine::new(AlertConfig::default());
    c.bench_function("alert_engine_evaluate", |b| {
        b.iter(|| {
            let events = engine.evaluate(black_box(&snap));
            black_box(events);
        });
    });
}

criterion_group!(
    benches,
    bench_process_filter_and_sort,
    bench_history_ring_and_ingest,
    bench_alert_evaluation
);
criterion_main!(benches);
