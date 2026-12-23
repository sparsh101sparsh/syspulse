use serde::{Deserialize, Serialize};

/// Summary statistics computed over a window of metric samples.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct SeriesStats {
    pub min: f64,
    pub max: f64,
    pub avg: f64,
    pub latest: f64,
    pub count: usize,
}

/// Computes min, max, average, and latest over an iterator of finite values.
/// Returns `None` if the iterator contains no finite samples.
pub fn compute_stats<I>(values: I) -> Option<SeriesStats>
where
    I: IntoIterator<Item = f64>,
{
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut sum = 0.0_f64;
    let mut latest = 0.0_f64;
    let mut count = 0_usize;

    for v in values {
        if !v.is_finite() {
            continue;
        }
        if v < min {
            min = v;
        }
        if v > max {
            max = v;
        }
        sum += v;
        latest = v;
        count += 1;
    }

    if count == 0 {
        None
    } else {
        Some(SeriesStats {
            min,
            max,
            avg: sum / count as f64,
            latest,
            count,
        })
    }
}

/// Tracks all-time session peaks across key resource dimensions.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct SessionPeaks {
    pub cpu_percent: f64,
    pub memory_percent: f64,
    pub swap_percent: f64,
    pub rx_bytes_per_sec: f64,
    pub tx_bytes_per_sec: f64,
}

impl SessionPeaks {
    pub fn update(
        &mut self,
        cpu_percent: f64,
        memory_percent: f64,
        swap_percent: f64,
        rx_bytes_per_sec: f64,
        tx_bytes_per_sec: f64,
    ) {
        if cpu_percent.is_finite() && cpu_percent > self.cpu_percent {
            self.cpu_percent = cpu_percent;
        }
        if memory_percent.is_finite() && memory_percent > self.memory_percent {
            self.memory_percent = memory_percent;
        }
        if swap_percent.is_finite() && swap_percent > self.swap_percent {
            self.swap_percent = swap_percent;
        }
        if rx_bytes_per_sec.is_finite() && rx_bytes_per_sec > self.rx_bytes_per_sec {
            self.rx_bytes_per_sec = rx_bytes_per_sec;
        }
        if tx_bytes_per_sec.is_finite() && tx_bytes_per_sec > self.tx_bytes_per_sec {
            self.tx_bytes_per_sec = tx_bytes_per_sec;
        }
    }
}
