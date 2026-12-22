use sysinfo::{Components, System};

use super::{CoreMetric, CpuMetrics};

/// Extracts overall CPU usage, per-core readings, frequency, temperature, and load averages.
pub fn collect_cpu(system: &System, components: &Components) -> CpuMetrics {
    let overall_usage_percent = sanitize_percent(system.global_cpu_usage() as f64);

    let cores: Vec<CoreMetric> = system
        .cpus()
        .iter()
        .enumerate()
        .map(|(idx, cpu)| {
            let raw_name = cpu.name().trim();
            let name = if raw_name.is_empty() {
                format!("Core {idx}")
            } else {
                raw_name.to_string()
            };
            let freq = normalize_cpu_frequency_mhz(cpu.frequency());
            CoreMetric {
                name,
                usage_percent: sanitize_percent(cpu.cpu_usage() as f64),
                frequency_mhz: freq,
            }
        })
        .collect();

    let frequency_mhz = cores.iter().filter_map(|c| c.frequency_mhz).max();
    let temperature_celsius = extract_cpu_temperature(components);
    let load = System::load_average();

    CpuMetrics {
        overall_usage_percent,
        cores,
        frequency_mhz,
        temperature_celsius,
        load_avg_1m: sanitize_non_negative(load.one),
        load_avg_5m: sanitize_non_negative(load.five),
        load_avg_15m: sanitize_non_negative(load.fifteen),
    }
}

/// Computes the average temperature across sensors likely belonging to the CPU/SoC package.
/// Returns `None` when the OS does not expose hardware temperature sensors.
fn extract_cpu_temperature(components: &Components) -> Option<f32> {
    let mut sum = 0.0_f32;
    let mut count = 0_usize;

    for component in components.list() {
        let label = component.label().to_ascii_lowercase();
        let is_cpu_sensor = label.contains("cpu")
            || label.contains("core")
            || label.contains("package")
            || label.contains("tctl")
            || label.contains("tdie")
            || label.contains("soc")
            || label.contains("pmu tdie");

        if !is_cpu_sensor {
            continue;
        }

        if let Some(temp) = component.temperature() {
            if temp.is_finite() && temp > -100.0 && temp < 150.0 {
                sum += temp;
                count += 1;
            }
        }
    }

    if count > 0 {
        Some(sum / count as f32)
    } else {
        None
    }
}

/// Rejects zero or implausibly low hardware clock readings (e.g. Apple Silicon
/// IOKit tables where sysinfo 0.33 can return single-digit MHz values).
pub fn normalize_cpu_frequency_mhz(raw_mhz: u64) -> Option<u64> {
    (raw_mhz >= 100).then_some(raw_mhz)
}

fn sanitize_percent(value: f64) -> f64 {
    if !value.is_finite() {
        0.0
    } else {
        value.clamp(0.0, 100.0)
    }
}

fn sanitize_non_negative(value: f64) -> f64 {
    if !value.is_finite() || value < 0.0 {
        0.0
    } else {
        value
    }
}
