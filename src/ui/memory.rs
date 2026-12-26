use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Axis, Block, Borders, Chart, Dataset, GraphType, Paragraph, Sparkline, Wrap};
use ratatui::Frame;

use crate::app::AppState;
use crate::collectors::{format_bytes, SystemSnapshot};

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
            Constraint::Length(10),
            Constraint::Length(6),
            Constraint::Min(6),
        ])
        .split(area);

    render_ram_panel(frame, vertical[0], state, snapshot, theme);
    render_swap_panel(frame, vertical[1], state, snapshot, theme);
    render_memory_history(frame, vertical[2], state, theme);
}

fn render_ram_panel(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    snapshot: &SystemSnapshot,
    theme: Theme,
) {
    let mem = &snapshot.memory;
    let bar_w = area.width.saturating_sub(32).clamp(10, 28) as usize;
    let style = theme.style_for_percent(mem.usage_percent, state.config.alerts.memory_threshold);
    let session_peak = state.aggregator.history.peaks().memory_percent;
    let win_stats = state.aggregator.history.memory_stats(state.time_window);

    let free_str = mem
        .free_bytes
        .map(format_bytes)
        .unwrap_or_else(|| "N/A".to_string());

    let stats_line = match win_stats {
        Some(s) => format!(
            "Avg {:.1}%  Min {:.1}%  Peak {:.1}%  |  Session Peak: {:.1}%",
            s.avg, s.min, s.max, session_peak
        ),
        None => format!("Session Peak: {:.1}%", session_peak),
    };

    let mut lines = vec![
        Line::from(vec![
            Span::styled("Usage:      ", theme.header),
            Span::styled(format_meter(mem.usage_percent, bar_w), style),
            Span::raw(format!(" {:>5.1}%", mem.usage_percent)),
        ]),
        Line::from(vec![
            Span::styled("Total:      ", theme.muted),
            Span::raw(format_bytes(mem.total_bytes)),
            Span::styled("   Used: ", theme.muted),
            Span::raw(format_bytes(mem.used_bytes)),
        ]),
        Line::from(vec![
            Span::styled("Available:  ", theme.muted),
            Span::raw(format_bytes(mem.available_bytes)),
            Span::styled("   Free (unallocated): ", theme.muted),
            Span::raw(free_str),
        ]),
        Line::from(vec![
            Span::styled(
                format!("Stats ({}): ", state.time_window.label()),
                theme.muted,
            ),
            Span::raw(stats_line),
        ]),
    ];

    if mem.usage_percent > state.config.alerts.memory_threshold {
        lines.push(Line::from(Span::styled(
            format!(
                "[WARNING] Memory usage ({:.1}%) exceeds configured threshold ({:.1}%)",
                mem.usage_percent, state.config.alerts.memory_threshold
            ),
            theme.crit,
        )));
    } else {
        lines.push(Line::from(Span::styled(
            "Note: Available includes reclaimable OS cache/buffers; Free counts strictly unused pages.",
            theme.muted,
        )));
    }

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(Span::styled(" Memory Monitor (RAM) ", theme.accent)),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn render_swap_panel(
    frame: &mut Frame,
    area: Rect,
    _state: &AppState,
    snapshot: &SystemSnapshot,
    theme: Theme,
) {
    let mem = &snapshot.memory;
    let bar_w = area.width.saturating_sub(32).clamp(10, 28) as usize;

    let lines = if mem.swap_total_bytes == 0 {
        vec![
            Line::from(Span::styled(
                "Swap is not configured or 0 bytes reported by the OS.",
                theme.muted,
            )),
        ]
    } else {
        let style = theme.style_for_percent(mem.swap_usage_percent, 85.0);
        vec![
            Line::from(vec![
                Span::styled("Swap Usage: ", theme.header),
                Span::styled(format_meter(mem.swap_usage_percent, bar_w), style),
                Span::raw(format!(" {:>5.1}%", mem.swap_usage_percent)),
            ]),
            Line::from(vec![
                Span::styled("Total:      ", theme.muted),
                Span::raw(format_bytes(mem.swap_total_bytes)),
                Span::styled("   Used: ", theme.muted),
                Span::raw(format_bytes(mem.swap_used_bytes)),
                Span::styled("   Available: ", theme.muted),
                Span::raw(format_bytes(mem.swap_available_bytes)),
            ]),
        ]
    };

    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(theme.border)
            .title(Span::styled(" Swap Space ", theme.accent)),
    );
    frame.render_widget(widget, area);
}

fn render_memory_history(frame: &mut Frame, area: Rect, state: &AppState, theme: Theme) {
    let samples = state.aggregator.history.samples_in_window(state.time_window);
    if samples.is_empty() {
        let empty = Paragraph::new("Collecting memory history samples...").block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(" Memory History "),
        );
        frame.render_widget(empty, area);
        return;
    }

    if area.width >= 78 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(68), Constraint::Percentage(32)])
            .split(area);

        render_ram_chart(frame, cols[0], state, &samples, theme);
        render_swap_sparkline(frame, cols[1], state, &samples, theme);
    } else {
        render_ram_chart(frame, area, state, &samples, theme);
    }
}

fn render_ram_chart(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    samples: &[&crate::metrics::history::SystemSample],
    theme: Theme,
) {
    let points: Vec<(f64, f64)> = samples
        .iter()
        .enumerate()
        .map(|(i, s)| (i as f64, s.memory_percent))
        .collect();
    let max_x = (points.len().saturating_sub(1)).max(1) as f64;

    let dataset = Dataset::default()
        .name("RAM %")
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
                    format!(" RAM History ({}) ", state.time_window.label()),
                    theme.accent,
                )),
        )
        .x_axis(
            Axis::default()
                .style(theme.muted)
                .bounds([0.0, max_x])
                .labels(vec![Span::raw("older"), Span::raw("now")]),
        )
        .y_axis(
            Axis::default()
                .style(theme.muted)
                .bounds([0.0, 100.0])
                .labels(vec![Span::raw("0%"), Span::raw("50%"), Span::raw("100%")]),
        );

    frame.render_widget(chart, area);
}

fn render_swap_sparkline(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    samples: &[&crate::metrics::history::SystemSample],
    theme: Theme,
) {
    let data: Vec<u64> = samples
        .iter()
        .map(|s| s.swap_percent.round().clamp(0.0, 100.0) as u64)
        .collect();

    let spark = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(Span::styled(
                    format!(" Swap Trend ({}) ", state.time_window.label()),
                    theme.muted,
                )),
        )
        .data(&data)
        .max(100)
        .style(theme.warn);
    frame.render_widget(spark, area);
}
