use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Sparkline, Wrap};
use ratatui::Frame;

use crate::app::AppState;
use crate::collectors::{format_bytes, format_duration, format_rate, SystemSnapshot};

use super::{format_meter, Theme};

pub fn render(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    snapshot: &SystemSnapshot,
    theme: Theme,
) {
    let show_stats = state.config.display.show_statistics && area.height >= 18;
    let main_constraints = if show_stats {
        vec![
            Constraint::Length(9),
            Constraint::Min(6),
            Constraint::Length(5),
        ]
    } else {
        vec![Constraint::Length(9), Constraint::Min(6)]
    };

    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints(main_constraints)
        .split(area);

    // Top row: Host summary + Resource meters
    let top_cols = if area.width >= 76 {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(44), Constraint::Percentage(56)])
            .split(vertical[0])
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(5), Constraint::Min(4)])
            .split(vertical[0])
    };

    render_system_info(frame, top_cols[0], state, snapshot, theme);
    render_resource_bars(frame, top_cols[1], state, snapshot, theme);

    // Middle row: Active alerts + Top processes quick preview
    let mid_cols = if area.width >= 82 {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(46), Constraint::Percentage(54)])
            .split(vertical[1])
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
            .split(vertical[1])
    };

    render_alerts_panel(frame, mid_cols[0], state, theme);
    render_top_processes_preview(frame, mid_cols[1], state, snapshot, theme);

    if show_stats && vertical.len() > 2 {
        render_mini_history(frame, vertical[2], state, theme);
    }
}

fn render_system_info(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    snapshot: &SystemSnapshot,
    theme: Theme,
) {
    let host = &snapshot.host;
    let lines = vec![
        Line::from(vec![
            Span::styled("Hostname:   ", theme.muted),
            Span::styled(&host.hostname, theme.header),
        ]),
        Line::from(vec![
            Span::styled("OS:         ", theme.muted),
            Span::raw(format!("{} {} ({})", host.os_name, host.os_version, host.architecture)),
        ]),
        Line::from(vec![
            Span::styled("CPU Model:  ", theme.muted),
            Span::raw(&host.cpu_brand),
        ]),
        Line::from(vec![
            Span::styled("Uptime:     ", theme.muted),
            Span::raw(format_duration(host.uptime_seconds)),
        ]),
        Line::from(vec![
            Span::styled("Processes:  ", theme.muted),
            Span::raw(format!("{}", snapshot.total_process_count)),
            Span::styled("  |  Interval: ", theme.muted),
            Span::raw(format!("{} ms", state.config.monitoring.refresh_interval_ms)),
        ]),
    ];

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(Span::styled(" System Overview ", theme.accent)),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn render_resource_bars(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    snapshot: &SystemSnapshot,
    theme: Theme,
) {
    let bar_width = area.width.saturating_sub(36).clamp(8, 22) as usize;
    let cpu_pct = snapshot.cpu.overall_usage_percent;
    let mem_pct = snapshot.memory.usage_percent;
    let disk_pct = state.aggregator.aggregate_disk_percent;

    let cpu_style = theme.style_for_percent(cpu_pct, state.config.alerts.cpu_threshold);
    let mem_style = theme.style_for_percent(mem_pct, state.config.alerts.memory_threshold);
    let disk_style = theme.style_for_percent(disk_pct, state.config.alerts.disk_threshold);

    let swap_line = if snapshot.memory.swap_total_bytes > 0 {
        format!(
            "{} / {} ({:.1}%)",
            format_bytes(snapshot.memory.swap_used_bytes),
            format_bytes(snapshot.memory.swap_total_bytes),
            snapshot.memory.swap_usage_percent
        )
    } else {
        "Disabled (0 B)".to_string()
    };

    let lines = vec![
        Line::from(vec![
            Span::styled("CPU     ", theme.header),
            Span::styled(format_meter(cpu_pct, bar_width), cpu_style),
            Span::raw(format!(" {:>5.1}%", cpu_pct)),
        ]),
        Line::from(vec![
            Span::styled("MEMORY  ", theme.header),
            Span::styled(format_meter(mem_pct, bar_width), mem_style),
            Span::raw(format!(
                " {:>5.1}% ({}/{})",
                mem_pct,
                format_bytes(snapshot.memory.used_bytes),
                format_bytes(snapshot.memory.total_bytes)
            )),
        ]),
        Line::from(vec![
            Span::styled("DISK    ", theme.header),
            Span::styled(format_meter(disk_pct, bar_width), disk_style),
            Span::raw(format!(" {:>5.1}%", disk_pct)),
        ]),
        Line::from(vec![
            Span::styled("SWAP    ", theme.muted),
            Span::raw(swap_line),
        ]),
        Line::from(vec![
            Span::styled("NETWORK ", theme.header),
            Span::styled(
                format!("RX: {}", format_rate(snapshot.total_rx_bytes_per_sec)),
                theme.ok,
            ),
            Span::raw("  |  "),
            Span::styled(
                format!("TX: {}", format_rate(snapshot.total_tx_bytes_per_sec)),
                theme.accent,
            ),
        ]),
    ];

    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(theme.border)
            .title(Span::styled(" Live Utilization ", theme.accent)),
    );
    frame.render_widget(widget, area);
}

fn render_alerts_panel(frame: &mut Frame, area: Rect, state: &AppState, theme: Theme) {
    let active = state.aggregator.alerts.active_alerts();
    let history = state.aggregator.alerts.history();

    let mut lines: Vec<Line> = Vec::new();
    if active.is_empty() {
        lines.push(Line::from(Span::styled(
            "No active resource threshold alerts.",
            theme.ok,
        )));
    } else {
        for alert in active.iter().take(4) {
            lines.push(Line::from(vec![
                Span::styled(format!("[{}] ", alert.severity), theme.crit),
                Span::raw(&alert.message),
            ]));
        }
    }

    if !history.is_empty() && area.height >= 7 {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("Recent Transitions:", theme.muted)));
        for ev in history.iter().take(3) {
            let style = match ev.event {
                crate::alerts::AlertEventKind::Triggered => theme.warn,
                crate::alerts::AlertEventKind::Cleared => theme.ok,
            };
            lines.push(Line::from(vec![
                Span::styled(format!("{} ", ev.timestamp.format("%H:%M:%S")), theme.muted),
                Span::styled(format!("[{}] ", ev.event), style),
                Span::raw(&ev.message),
            ]));
        }
    }

    let title = if active.is_empty() {
        " Alerts "
    } else {
        " Alerts (ACTIVE) "
    };

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(if active.is_empty() { theme.border } else { theme.crit })
                .title(Span::styled(title, if active.is_empty() { theme.accent } else { theme.crit })),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn render_top_processes_preview(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    snapshot: &SystemSnapshot,
    theme: Theme,
) {
    let procs = crate::collectors::processes::filter_and_sort_processes(
        &snapshot.processes,
        "",
        crate::collectors::processes::ProcessStatusFilter::All,
        crate::collectors::processes::ProcessSortColumn::Cpu,
        crate::collectors::processes::SortOrder::Descending,
        area.height.saturating_sub(3) as usize,
    );

    let mut lines = Vec::with_capacity(procs.len() + 1);
    lines.push(Line::from(Span::styled(
        format!("{:<7} {:<20} {:>7} {:>10}", "PID", "NAME", "CPU%", "MEM"),
        theme.header,
    )));

    for p in procs {
        let cpu_style = theme.style_for_percent(p.cpu_usage_percent, state.config.alerts.cpu_threshold);
        lines.push(Line::from(vec![
            Span::raw(format!("{:<7} ", p.pid)),
            Span::raw(format!("{:<20} ", truncate_name(&p.name, 20))),
            Span::styled(format!("{:>6.1}% ", p.cpu_usage_percent), cpu_style),
            Span::raw(format!("{:>10}", format_bytes(p.memory_bytes))),
        ]));
    }

    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(theme.border)
            .title(Span::styled(" Top Processes by CPU (press 2 for full view) ", theme.accent)),
    );
    frame.render_widget(widget, area);
}

fn render_mini_history(frame: &mut Frame, area: Rect, state: &AppState, theme: Theme) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(area);

    let samples = state.aggregator.history.samples_in_window(state.time_window);
    let cpu_data: Vec<u64> = samples
        .iter()
        .map(|s| s.cpu_percent.round().clamp(0.0, 100.0) as u64)
        .collect();
    let mem_data: Vec<u64> = samples
        .iter()
        .map(|s| s.memory_percent.round().clamp(0.0, 100.0) as u64)
        .collect();

    let cpu_spark = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(Span::styled(
                    format!(" CPU Trend ({}) ", state.time_window.label()),
                    theme.muted,
                )),
        )
        .data(&cpu_data)
        .max(100)
        .style(theme.ok);

    let mem_spark = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(Span::styled(
                    format!(" Memory Trend ({}) ", state.time_window.label()),
                    theme.muted,
                )),
        )
        .data(&mem_data)
        .max(100)
        .style(theme.accent);

    frame.render_widget(cpu_spark, cols[0]);
    frame.render_widget(mem_spark, cols[1]);
}

fn truncate_name(s: &str, max_len: usize) -> String {
    if s.chars().count() <= max_len {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_len.saturating_sub(1)).collect();
    out.push('…');
    out
}
