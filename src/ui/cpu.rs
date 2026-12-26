use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Axis, Block, Borders, Chart, Dataset, GraphType, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::AppState;
use crate::collectors::SystemSnapshot;

use super::{format_meter, Theme};

pub fn render(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    snapshot: &SystemSnapshot,
    theme: Theme,
) {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(6),
            Constraint::Min(6),
            Constraint::Min(7),
        ])
        .split(area);

    render_cpu_summary(frame, vertical[0], state, snapshot, theme);
    render_per_core_grid(frame, vertical[1], state, snapshot, theme);
    render_cpu_history_chart(frame, vertical[2], state, theme);
}

fn render_cpu_summary(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    snapshot: &SystemSnapshot,
    theme: Theme,
) {
    let overall = snapshot.cpu.overall_usage_percent;
    let stats = state.aggregator.history.cpu_stats(state.time_window);
    let session_peak = state.aggregator.history.peaks().cpu_percent;

    let freq_str = snapshot
        .cpu
        .frequency_mhz
        .map(|f| format!("{f} MHz"))
        .unwrap_or_else(|| "N/A".to_string());
    let temp_str = snapshot
        .cpu
        .temperature_celsius
        .map(|t| format!("{t:.1} C"))
        .unwrap_or_else(|| "N/A".to_string());

    let (avg_str, min_str, win_peak_str) = match stats {
        Some(s) => (
            format!("{:.1}%", s.avg),
            format!("{:.1}%", s.min),
            format!("{:.1}%", s.max),
        ),
        None => ("N/A".to_string(), "N/A".to_string(), "N/A".to_string()),
    };

    let meter_width = area.width.saturating_sub(34).clamp(10, 28) as usize;
    let overall_style = theme.style_for_percent(overall, state.config.alerts.cpu_threshold);

    let lines = vec![
        Line::from(vec![
            Span::styled("Overall:     ", theme.header),
            Span::styled(format_meter(overall, meter_width), overall_style),
            Span::raw(format!(" {:>5.1}%", overall)),
        ]),
        Line::from(vec![
            Span::styled("Model:       ", theme.muted),
            Span::raw(&snapshot.host.cpu_brand),
            Span::styled("  |  Freq: ", theme.muted),
            Span::raw(freq_str),
            Span::styled("  |  Temp: ", theme.muted),
            Span::raw(temp_str),
        ]),
        Line::from(vec![
            Span::styled(
                format!("Window ({}): ", state.time_window.label()),
                theme.muted,
            ),
            Span::raw(format!("Avg {avg_str}  Min {min_str}  Peak {win_peak_str}")),
            Span::styled("  |  Session Peak: ", theme.muted),
            Span::styled(format!("{session_peak:.1}%"), theme.accent),
        ]),
        Line::from(vec![
            Span::styled("Load Avg:    ", theme.muted),
            Span::raw(format!(
                "{:.2} (1m), {:.2} (5m), {:.2} (15m)",
                snapshot.cpu.load_avg_1m,
                snapshot.cpu.load_avg_5m,
                snapshot.cpu.load_avg_15m
            )),
        ]),
    ];

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(Span::styled(" CPU Monitor ", theme.accent)),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn render_per_core_grid(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    snapshot: &SystemSnapshot,
    theme: Theme,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme.border)
        .title(Span::styled(
            format!(" Per-Core Utilization ({} logical) ", snapshot.cpu.cores.len()),
            theme.accent,
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if snapshot.cpu.cores.is_empty() || inner.width < 12 || inner.height == 0 {
        return;
    }

    let num_cols: usize = if inner.width >= 90 && snapshot.cpu.cores.len() > 4 {
        2
    } else {
        1
    };

    let col_constraints = vec![Constraint::Percentage((100 / num_cols) as u16); num_cols];
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(col_constraints)
        .split(inner);

    let per_col = snapshot.cpu.cores.len().div_ceil(num_cols);
    for (col_idx, col_rect) in cols.iter().enumerate() {
        let start = col_idx * per_col;
        let end = (start + per_col).min(snapshot.cpu.cores.len());
        if start >= end {
            continue;
        }

        let bar_w = col_rect.width.saturating_sub(24).clamp(6, 20) as usize;
        let mut lines = Vec::new();
        for core in &snapshot.cpu.cores[start..end] {
            let style = theme.style_for_percent(core.usage_percent, state.config.alerts.cpu_threshold);
            let freq_tag = core
                .frequency_mhz
                .map(|f| format!(" {f}MHz"))
                .unwrap_or_default();
            lines.push(Line::from(vec![
                Span::styled(format!("{:<7} ", truncate_core(&core.name, 7)), theme.muted),
                Span::styled(format_meter(core.usage_percent, bar_w), style),
                Span::raw(format!(" {:>5.1}%{freq_tag}", core.usage_percent)),
            ]));
        }
        frame.render_widget(Paragraph::new(lines), *col_rect);
    }
}

fn render_cpu_history_chart(frame: &mut Frame, area: Rect, state: &AppState, theme: Theme) {
    let samples = state.aggregator.history.samples_in_window(state.time_window);
    if samples.is_empty() {
        let empty = Paragraph::new("Collecting historical CPU samples...").block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(" CPU History "),
        );
        frame.render_widget(empty, area);
        return;
    }

    let points: Vec<(f64, f64)> = samples
        .iter()
        .enumerate()
        .map(|(i, s)| (i as f64, s.cpu_percent))
        .collect();
    let max_x = (points.len().saturating_sub(1)).max(1) as f64;
    let window_secs = state
        .time_window
        .duration()
        .map(|d| format!("-{}s", d.num_seconds()))
        .unwrap_or_else(|| "start".to_string());

    let dataset = Dataset::default()
        .name("CPU %")
        .marker(Marker::Braille)
        .graph_type(GraphType::Line)
        .style(theme.accent)
        .data(&points);

    let chart = Chart::new(vec![dataset])
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(Span::styled(
                    format!(" CPU History ({}) ", state.time_window.label()),
                    theme.accent,
                )),
        )
        .x_axis(
            Axis::default()
                .style(theme.muted)
                .bounds([0.0, max_x])
                .labels(vec![Span::raw(window_secs), Span::raw("now")]),
        )
        .y_axis(
            Axis::default()
                .style(theme.muted)
                .bounds([0.0, 100.0])
                .labels(vec![Span::raw("0%"), Span::raw("50%"), Span::raw("100%")]),
        );

    frame.render_widget(chart, area);
}

fn truncate_core(s: &str, max_len: usize) -> String {
    if s.chars().count() <= max_len {
        return s.to_string();
    }
    s.chars().take(max_len).collect()
}
