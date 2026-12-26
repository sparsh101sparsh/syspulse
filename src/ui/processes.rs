use chrono::{DateTime, Utc};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Sparkline, Table, TableState, Wrap};
use ratatui::Frame;

use crate::app::{AppState, InputMode};
use crate::collectors::processes::disk_activity_bytes;
use crate::collectors::{format_bytes, format_duration, SystemSnapshot};
use crate::metrics::statistics::compute_stats;

use super::Theme;

pub fn render(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    snapshot: &SystemSnapshot,
    theme: Theme,
) {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(5)])
        .split(area);

    let visible = state.visible_processes();
    render_toolbar(frame, vertical[0], state, visible.len(), snapshot.total_process_count, theme);

    let show_details = state.show_process_details && area.width >= 74 && vertical[1].height >= 8;
    if show_details {
        let split = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
            .split(vertical[1]);

        render_table(frame, split[0], state, &visible, theme);
        render_detail_panel(frame, split[1], state, theme);
    } else {
        render_table(frame, vertical[1], state, &visible, theme);
    }
}

fn render_toolbar(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    shown: usize,
    total: usize,
    theme: Theme,
) {
    let searching = state.input_mode == InputMode::ProcessSearch;
    let search_text = if state.process_search.is_empty() && !searching {
        "(press / to search name or PID)".to_string()
    } else if searching {
        format!("{}_", state.process_search)
    } else {
        state.process_search.clone()
    };

    let line = Line::from(vec![
        Span::styled("Search: ", if searching { theme.accent } else { theme.muted }),
        Span::styled(search_text, if searching { theme.header } else { theme.muted }),
        Span::raw("   "),
        Span::styled("Status: ", theme.muted),
        Span::styled(state.process_status_filter.label(), theme.accent),
        Span::raw("   "),
        Span::styled("Sort: ", theme.muted),
        Span::styled(
            format!(
                "{} {}",
                state.process_sort_col.label(),
                state.process_sort_order.arrow()
            ),
            theme.accent,
        ),
        Span::raw("   "),
        Span::styled(format!("Showing {shown}/{total}"), theme.muted),
    ]);

    let widget = Paragraph::new(line).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(if searching { theme.accent } else { theme.border })
            .title(" Process Filter & Sort "),
    );
    frame.render_widget(widget, area);
}

fn render_table(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    visible: &[&crate::collectors::ProcessEntry],
    theme: Theme,
) {
    let header = Row::new(vec![
        Cell::from("PID"),
        Cell::from("NAME"),
        Cell::from("CPU%"),
        Cell::from("MEMORY"),
        Cell::from("DISK I/O"),
        Cell::from("THR"),
        Cell::from("STATUS"),
    ])
    .style(theme.header);

    let rows: Vec<Row> = visible
        .iter()
        .map(|p| {
            let disk_str = if p.disk_read_bytes.is_some() || p.total_disk_read_bytes.is_some() {
                format_bytes(disk_activity_bytes(p))
            } else {
                "N/A".to_string()
            };
            let thr_str = p
                .thread_count
                .map(|t| t.to_string())
                .unwrap_or_else(|| "N/A".to_string());

            Row::new(vec![
                Cell::from(p.pid.to_string()),
                Cell::from(p.name.as_str()),
                Cell::from(format!("{:.1}%", p.cpu_usage_percent)),
                Cell::from(format_bytes(p.memory_bytes)),
                Cell::from(disk_str),
                Cell::from(thr_str),
                Cell::from(p.status.to_string()),
            ])
        })
        .collect();

    let widths = [
        Constraint::Length(7),
        Constraint::Min(14),
        Constraint::Length(7),
        Constraint::Length(10),
        Constraint::Length(10),
        Constraint::Length(5),
        Constraint::Length(9),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(Span::styled(" Processes ", theme.accent)),
        )
        .row_highlight_style(theme.selected)
        .highlight_symbol("▸ ");

    let mut table_state = TableState::default();
    if !visible.is_empty() {
        table_state.select(Some(state.selected_process_idx.min(visible.len() - 1)));
    }
    frame.render_stateful_widget(table, area, &mut table_state);
}

fn render_detail_panel(frame: &mut Frame, area: Rect, state: &AppState, theme: Theme) {
    let selected = state.selected_process();
    let history = state.selected_process_history();

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme.border)
        .title(Span::styled(" Process Details & History ", theme.accent));

    if selected.is_none() && history.is_none() {
        frame.render_widget(
            Paragraph::new("Select a process to inspect details and history.").block(block),
            area,
        );
        return;
    }

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let show_history_charts = inner.height >= 14 && history.is_some();
    let chunks = if show_history_charts {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(9), Constraint::Length(4), Constraint::Length(4)])
            .split(inner)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(1)])
            .split(inner)
    };

    let mut lines: Vec<Line> = Vec::new();
    if let Some(hist) = history {
        if hist.terminated {
            lines.push(Line::from(Span::styled(
                "[TERMINATED] Preserved session history",
                theme.crit,
            )));
        }
    }

    if let Some(p) = selected {
        let start_str = DateTime::<Utc>::from_timestamp(p.start_time_epoch as i64, 0)
            .map(|dt| dt.format("%Y-%m-%d %H:%M:%S UTC").to_string())
            .unwrap_or_else(|| "N/A".to_string());

        lines.push(Line::from(vec![
            Span::styled("Name:      ", theme.muted),
            Span::styled(&p.name, theme.header),
            Span::raw(format!(" (PID {})", p.pid)),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Status:    ", theme.muted),
            Span::raw(p.status.to_string()),
            Span::styled("  Parent: ", theme.muted),
            Span::raw(
                p.parent_pid
                    .map(|pp| pp.to_string())
                    .unwrap_or_else(|| "N/A".to_string()),
            ),
            Span::styled("  Threads: ", theme.muted),
            Span::raw(
                p.thread_count
                    .map(|t| t.to_string())
                    .unwrap_or_else(|| "N/A".to_string()),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled("CPU:       ", theme.muted),
            Span::raw(format!("{:.1}%", p.cpu_usage_percent)),
            Span::styled("  RSS: ", theme.muted),
            Span::raw(format_bytes(p.memory_bytes)),
            Span::styled("  Virt: ", theme.muted),
            Span::raw(format_bytes(p.virtual_memory_bytes)),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Disk R/W:  ", theme.muted),
            Span::raw(format!(
                "{} / {}",
                p.total_disk_read_bytes
                    .map(format_bytes)
                    .unwrap_or_else(|| "N/A".to_string()),
                p.total_disk_written_bytes
                    .map(format_bytes)
                    .unwrap_or_else(|| "N/A".to_string())
            )),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Started:   ", theme.muted),
            Span::raw(start_str),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Run Time:  ", theme.muted),
            Span::raw(format_duration(p.run_time_seconds)),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Exe Path:  ", theme.muted),
            Span::raw(p.exe_path.as_deref().unwrap_or("Restricted / N/A")),
        ]));
    } else if let Some(hist) = history {
        lines.push(Line::from(vec![
            Span::styled("Name:      ", theme.muted),
            Span::styled(&hist.name, theme.header),
            Span::raw(format!(" (PID {})", hist.key.pid)),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Exe Path:  ", theme.muted),
            Span::raw(hist.exe_path.as_deref().unwrap_or("Restricted / N/A")),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Samples:   ", theme.muted),
            Span::raw(format!("{} recorded", hist.samples.len())),
        ]));
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), chunks[0]);

    if show_history_charts {
        if let Some(hist) = history {
            let cpu_vals: Vec<f64> = hist.samples.iter().map(|s| s.cpu_percent).collect();
            let cpu_spark_vals: Vec<u64> = cpu_vals
                .iter()
                .map(|v| v.round().clamp(0.0, 100.0) as u64)
                .collect();
            let cpu_stats_label = compute_stats(cpu_vals)
                .map(|s| format!(" CPU History (avg {:.1}%, max {:.1}%) ", s.avg, s.max))
                .unwrap_or_else(|| " CPU History ".to_string());

            let cpu_spark = Sparkline::default()
                .block(
                    Block::default()
                        .borders(Borders::TOP)
                        .border_style(theme.border)
                        .title(Span::styled(cpu_spark_label(&cpu_stats_label), theme.muted)),
                )
                .data(&cpu_spark_vals)
                .max(100)
                .style(theme.ok);
            frame.render_widget(cpu_spark, chunks[1]);

            let mem_vals: Vec<u64> = hist
                .samples
                .iter()
                .map(|s| s.memory_bytes / 1024) // KiB scale for sparkline
                .collect();
            let mem_max = hist
                .samples
                .iter()
                .map(|s| s.memory_bytes)
                .max()
                .unwrap_or(0);
            let mem_spark = Sparkline::default()
                .block(
                    Block::default()
                        .borders(Borders::TOP)
                        .border_style(theme.border)
                        .title(Span::styled(
                            format!(" Memory History (peak {}) ", format_bytes(mem_max)),
                            theme.muted,
                        )),
                )
                .data(&mem_vals)
                .style(theme.accent);
            frame.render_widget(mem_spark, chunks[2]);
        }
    }
}

fn cpu_spark_label(label: &str) -> &str {
    label
}
