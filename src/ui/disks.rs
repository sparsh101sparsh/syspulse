use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Table, TableState, Wrap};
use ratatui::Frame;

use crate::app::{AppState, InputMode};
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
            Constraint::Length(3),
            Constraint::Min(6),
            Constraint::Length(6),
        ])
        .split(area);

    let visible = state.visible_disks();
    render_toolbar(frame, vertical[0], state, visible.len(), snapshot.disks.len(), theme);
    render_table(frame, vertical[1], state, &visible, theme);
    render_selected_disk(frame, vertical[2], state, &visible, theme);
}

fn render_toolbar(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    shown: usize,
    total: usize,
    theme: Theme,
) {
    let filtering = state.input_mode == InputMode::DiskFilter;
    let filter_text = if state.disk_filter.is_empty() && !filtering {
        "(press / to filter mount, name, or fs)".to_string()
    } else if filtering {
        format!("{}_", state.disk_filter)
    } else {
        state.disk_filter.clone()
    };

    let line = Line::from(vec![
        Span::styled("Filter: ", if filtering { theme.accent } else { theme.muted }),
        Span::styled(filter_text, if filtering { theme.header } else { theme.muted }),
        Span::raw("   "),
        Span::styled("Hide Read-Only [v]: ", theme.muted),
        Span::styled(
            if state.hide_readonly_disks { "Yes" } else { "No" },
            theme.accent,
        ),
        Span::raw("   "),
        Span::styled(format!("Volumes {shown}/{total}"), theme.muted),
    ]);

    let widget = Paragraph::new(line).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(if filtering { theme.accent } else { theme.border })
            .title(" Disk Volumes "),
    );
    frame.render_widget(widget, area);
}

fn render_table(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    visible: &[&crate::collectors::DiskMetrics],
    theme: Theme,
) {
    let header = Row::new(vec![
        Cell::from("MOUNT POINT"),
        Cell::from("NAME"),
        Cell::from("FS"),
        Cell::from("KIND"),
        Cell::from("TOTAL"),
        Cell::from("USED"),
        Cell::from("AVAIL"),
        Cell::from("USE%"),
        Cell::from("STATE"),
    ])
    .style(theme.header);

    let threshold = state.config.alerts.disk_threshold;
    let rows: Vec<Row> = visible
        .iter()
        .map(|d| {
            let warn_flag = if !d.is_read_only && d.usage_percent > threshold {
                "! LOW"
            } else if d.is_read_only {
                "RO"
            } else if d.is_removable {
                "REM"
            } else {
                "OK"
            };
            let style = if !d.is_read_only && d.usage_percent > threshold {
                theme.crit
            } else {
                theme.ok
            };

            Row::new(vec![
                Cell::from(d.mount_point.as_str()),
                Cell::from(d.name.as_str()),
                Cell::from(d.file_system.as_deref().unwrap_or("N/A")),
                Cell::from(d.kind.to_string()),
                Cell::from(format_bytes(d.total_bytes)),
                Cell::from(format_bytes(d.used_bytes)),
                Cell::from(format_bytes(d.available_bytes)),
                Cell::from(format!("{:.1}%", d.usage_percent)).style(style),
                Cell::from(warn_flag),
            ])
        })
        .collect();

    let widths = [
        Constraint::Min(18),
        Constraint::Min(14),
        Constraint::Length(7),
        Constraint::Length(8),
        Constraint::Length(10),
        Constraint::Length(10),
        Constraint::Length(10),
        Constraint::Length(7),
        Constraint::Length(6),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(Span::styled(" Mounted Filesystems ", theme.accent)),
        )
        .row_highlight_style(theme.selected)
        .highlight_symbol("▸ ");

    let mut table_state = TableState::default();
    if !visible.is_empty() {
        table_state.select(Some(state.selected_disk_idx.min(visible.len() - 1)));
    }
    frame.render_stateful_widget(table, area, &mut table_state);
}

fn render_selected_disk(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    visible: &[&crate::collectors::DiskMetrics],
    theme: Theme,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme.border)
        .title(Span::styled(" Volume Inspector ", theme.accent));

    let Some(disk) = visible.get(state.selected_disk_idx).copied() else {
        frame.render_widget(Paragraph::new("No matching volumes.").block(block), area);
        return;
    };

    let bar_w = area.width.saturating_sub(32).clamp(10, 28) as usize;
    let style = theme.style_for_percent(disk.usage_percent, state.config.alerts.disk_threshold);

    let mut lines = vec![
        Line::from(vec![
            Span::styled("Volume:     ", theme.muted),
            Span::styled(&disk.name, theme.header),
            Span::raw(format!(
                "  |  Mount: {}  |  FS: {}  |  Kind: {}",
                disk.mount_point,
                disk.file_system.as_deref().unwrap_or("N/A"),
                disk.kind
            )),
        ]),
        Line::from(vec![
            Span::styled("Capacity:   ", theme.muted),
            Span::styled(format_meter(disk.usage_percent, bar_w), style),
            Span::raw(format!(
                " {:>5.1}%  ({} used / {} total, {} free)",
                disk.usage_percent,
                format_bytes(disk.used_bytes),
                format_bytes(disk.total_bytes),
                format_bytes(disk.available_bytes)
            )),
        ]),
    ];

    if !disk.is_read_only && disk.usage_percent > state.config.alerts.disk_threshold {
        lines.push(Line::from(Span::styled(
            format!(
                "[WARNING] Low storage on {}: {:.1}% used (threshold {:.1}%)",
                disk.mount_point, disk.usage_percent, state.config.alerts.disk_threshold
            ),
            theme.crit,
        )));
    } else if disk.is_read_only {
        lines.push(Line::from(Span::styled(
            "Read-only volume (excluded from low-storage alert triggers).",
            theme.muted,
        )));
    }

    frame.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: true }), area);
}
