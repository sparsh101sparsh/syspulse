use std::collections::HashMap;
use std::time::Instant;

use sysinfo::Networks;

use super::NetworkMetrics;

#[derive(Debug, Clone, Copy)]
struct InterfaceBaseline {
    total_rx_bytes: u64,
    total_tx_bytes: u64,
    observed_at: Instant,
}

/// Tracks previous cumulative byte counters per interface so transfer rates can be computed
/// cleanly while handling counter resets and interface disappearance/reappearance.
#[derive(Debug, Default)]
pub struct NetworkTracker {
    baselines: HashMap<String, InterfaceBaseline>,
}

impl NetworkTracker {
    /// Reads current interface counters and computes per-interface RX/TX rates (bytes/sec).
    pub fn collect(&mut self, networks: &Networks, now: Instant) -> Vec<NetworkMetrics> {
        let mut next_baselines = HashMap::with_capacity(networks.list().len());
        let mut metrics = Vec::with_capacity(networks.list().len());

        for (name, data) in networks.list() {
            let total_rx = data.total_received();
            let total_tx = data.total_transmitted();

            let (rx_rate, tx_rate) = match self.baselines.get(name) {
                Some(prev) => {
                    let elapsed_secs = now.saturating_duration_since(prev.observed_at).as_secs_f64();
                    (
                        calculate_transfer_rate(prev.total_rx_bytes, total_rx, elapsed_secs),
                        calculate_transfer_rate(prev.total_tx_bytes, total_tx, elapsed_secs),
                    )
                }
                None => (0.0, 0.0),
            };

            next_baselines.insert(
                name.clone(),
                InterfaceBaseline {
                    total_rx_bytes: total_rx,
                    total_tx_bytes: total_tx,
                    observed_at: now,
                },
            );

            let mtu = data.mtu();
            let is_loopback = is_loopback_interface(name);

            metrics.push(NetworkMetrics {
                interface_name: name.clone(),
                total_rx_bytes: total_rx,
                total_tx_bytes: total_tx,
                total_rx_packets: data.total_packets_received(),
                total_tx_packets: data.total_packets_transmitted(),
                total_rx_errors: data.total_errors_on_received(),
                total_tx_errors: data.total_errors_on_transmitted(),
                rx_bytes_per_sec: rx_rate,
                tx_bytes_per_sec: tx_rate,
                is_loopback,
                mtu: (mtu > 0).then_some(mtu),
            });
        }

        // Replacing the map drops interfaces that disappeared so reappearance starts fresh.
        self.baselines = next_baselines;

        metrics.sort_by(|a, b| a.interface_name.cmp(&b.interface_name));
        metrics
    }
}

/// Computes `(current - previous) / elapsed_secs`, returning `0.0` on counter resets
/// (`current < previous`) or non-positive elapsed intervals.
pub fn calculate_transfer_rate(previous_bytes: u64, current_bytes: u64, elapsed_secs: f64) -> f64 {
    if !elapsed_secs.is_finite() || elapsed_secs <= 0.0 {
        return 0.0;
    }
    match current_bytes.checked_sub(previous_bytes) {
        Some(delta) => (delta as f64) / elapsed_secs,
        None => 0.0, // Counter wrapped or reset by driver/interface restart.
    }
}

/// Aggregates total RX and TX transfer rates across non-loopback interfaces
/// (falling back to all interfaces if only loopback exists).
pub fn aggregate_rates(interfaces: &[NetworkMetrics]) -> (f64, f64) {
    let non_loopback: Vec<&NetworkMetrics> =
        interfaces.iter().filter(|n| !n.is_loopback).collect();
    let source: Vec<&NetworkMetrics> = if non_loopback.is_empty() {
        interfaces.iter().collect()
    } else {
        non_loopback
    };

    source.iter().fold((0.0, 0.0), |(rx, tx), iface| {
        (rx + iface.rx_bytes_per_sec, tx + iface.tx_bytes_per_sec)
    })
}

fn is_loopback_interface(name: &str) -> bool {
    name == "lo" || name.starts_with("lo0")
}
