use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Sparkline, Table, TableState, Wrap};
use ratatui::Frame;

use crate::app::{AppState, InputMode};
use crate::collectors::{bytes_per_sec_to_mbps, format_bytes, format_rate, SystemSnapshot};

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
        .constraints([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(4),
            Constraint::Length(7),
        ])
        .split(area);

    let visible = state.visible_networks();
    render_toolbar(
        frame,
        vertical[0],
        state,
        snapshot,
        visible.len(),
        snapshot.networks.len(),
        theme,
    );
    render_table(frame, vertical[1], state, &visible, theme);
    render_selected_interface(frame, vertical[2], state, &visible, theme);
    render_traffic_history(frame, vertical[3], state, theme);
}

fn render_toolbar(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    snapshot: &SystemSnapshot,
    shown: usize,
    total: usize,
    theme: Theme,
) {
    let filtering = state.input_mode == InputMode::NetworkFilter;
    let filter_text = if state.network_filter.is_empty() && !filtering {
        "(press / to filter interface)".to_string()
    } else if filtering {
        format!("{}_", state.network_filter)
    } else {
        state.network_filter.clone()
    };

    let total_mbps = bytes_per_sec_to_mbps(
        snapshot.total_rx_bytes_per_sec + snapshot.total_tx_bytes_per_sec,
    );
    let rate_style = if total_mbps > state.config.alerts.network_threshold_mbps {
        theme.crit
    } else {
        theme.ok
    };

    let line = Line::from(vec![
        Span::styled("Filter: ", if filtering { theme.accent } else { theme.muted }),
        Span::styled(filter_text, if filtering { theme.header } else { theme.muted }),
        Span::raw("   "),
        Span::styled("Hide Loopback [l]: ", theme.muted),
        Span::styled(if state.hide_loopback { "Yes" } else { "No" }, theme.accent),
        Span::raw("   "),
        Span::styled(
            format!(
                "RX {} | TX {} ({:.2} Mbps)",
                format_rate(snapshot.total_rx_bytes_per_sec),
                format_rate(snapshot.total_tx_bytes_per_sec),
                total_mbps
            ),
            rate_style,
        ),
        Span::raw("   "),
        Span::styled(format!("({shown}/{total})"), theme.muted),
    ]);

    let widget = Paragraph::new(line).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(if filtering { theme.accent } else { theme.border })
            .title(" Network Interfaces "),
    );
    frame.render_widget(widget, area);
}

fn render_table(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    visible: &[&crate::collectors::NetworkMetrics],
    theme: Theme,
) {
    let header = Row::new(vec![
        Cell::from("INTERFACE"),
        Cell::from("RX RATE"),
        Cell::from("TX RATE"),
        Cell::from("TOTAL RX"),
        Cell::from("TOTAL TX"),
        Cell::from("PKTS RX/TX"),
        Cell::from("ERRORS"),
        Cell::from("MTU"),
    ])
    .style(theme.header);

    let rows: Vec<Row> = visible
        .iter()
        .map(|n| {
            let mtu_str = n
                .mtu
                .map(|m| m.to_string())
                .unwrap_or_else(|| "N/A".to_string());
            let label = if n.is_loopback {
                format!("{} (lo)", n.interface_name)
            } else {
                n.interface_name.clone()
            };

            Row::new(vec![
                Cell::from(label),
                Cell::from(format_rate(n.rx_bytes_per_sec)).style(theme.ok),
                Cell::from(format_rate(n.tx_bytes_per_sec)).style(theme.accent),
                Cell::from(format_bytes(n.total_rx_bytes)),
                Cell::from(format_bytes(n.total_tx_bytes)),
                Cell::from(format!("{}/{}", n.total_rx_packets, n.total_tx_packets)),
                Cell::from(format!("{}/{}", n.total_rx_errors, n.total_tx_errors)),
                Cell::from(mtu_str),
            ])
        })
        .collect();

    let widths = [
        Constraint::Min(14),
        Constraint::Length(12),
        Constraint::Length(12),
        Constraint::Length(11),
        Constraint::Length(11),
        Constraint::Length(16),
        Constraint::Length(9),
        Constraint::Length(6),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(Span::styled(" Interface Counters & Transfer Rates ", theme.accent)),
        )
        .row_highlight_style(theme.selected)
        .highlight_symbol("▸ ");

    let mut table_state = TableState::default();
    if !visible.is_empty() {
        table_state.select(Some(state.selected_network_idx.min(visible.len() - 1)));
    }
    frame.render_stateful_widget(table, area, &mut table_state);
}

fn render_selected_interface(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    visible: &[&crate::collectors::NetworkMetrics],
    theme: Theme,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme.border)
        .title(Span::styled(" Selected Interface ", theme.accent));

    let Some(iface) = visible.get(state.selected_network_idx).copied() else {
        frame.render_widget(Paragraph::new("No matching interfaces.").block(block), area);
        return;
    };

    let lines = vec![
        Line::from(vec![
            Span::styled("Interface: ", theme.muted),
            Span::styled(&iface.interface_name, theme.header),
            Span::raw(format!(
                "   Download: {}   Upload: {}   MTU: {}",
                format_rate(iface.rx_bytes_per_sec),
                format_rate(iface.tx_bytes_per_sec),
                iface
                    .mtu
                    .map(|m| m.to_string())
                    .unwrap_or_else(|| "N/A".to_string())
            )),
        ]),
        Line::from(vec![
            Span::styled("Totals:    ", theme.muted),
            Span::raw(format!(
                "Received {} ({} pkts, {} err)  |  Sent {} ({} pkts, {} err)",
                format_bytes(iface.total_rx_bytes),
                iface.total_rx_packets,
                iface.total_rx_errors,
                format_bytes(iface.total_tx_bytes),
                iface.total_tx_packets,
                iface.total_tx_errors
            )),
        ]),
    ];

    frame.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: true }), area);
}

fn render_traffic_history(frame: &mut Frame, area: Rect, state: &AppState, theme: Theme) {
    let samples = state.aggregator.history.samples_in_window(state.time_window);
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(area);

    // Scale bytes/sec to KiB/s for Sparkline integer rendering while displaying exact stats in titles.
    let rx_data: Vec<u64> = samples
        .iter()
        .map(|s| (s.rx_bytes_per_sec / 1024.0).round().max(0.0) as u64)
        .collect();
    let tx_data: Vec<u64> = samples
        .iter()
        .map(|s| (s.tx_bytes_per_sec / 1024.0).round().max(0.0) as u64)
        .collect();

    let rx_title = match state.aggregator.history.rx_stats(state.time_window) {
        Some(st) => format!(
            " Download History ({}) | Avg {} Peak {} ",
            state.time_window.label(),
            format_rate(st.avg),
            format_rate(st.max)
        ),
        None => format!(" Download History ({}) ", state.time_window.label()),
    };

    let tx_title = match state.aggregator.history.tx_stats(state.time_window) {
        Some(st) => format!(
            " Upload History ({}) | Avg {} Peak {} ",
            state.time_window.label(),
            format_rate(st.avg),
            format_rate(st.max)
        ),
        None => format!(" Upload History ({}) ", state.time_window.label()),
    };

    let rx_spark = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(Span::styled(rx_title, theme.ok)),
        )
        .data(&rx_data)
        .style(theme.ok);

    let tx_spark = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border)
                .title(Span::styled(tx_title, theme.accent)),
        )
        .data(&tx_data)
        .style(theme.accent);

    frame.render_widget(rx_spark, cols[0]);
    frame.render_widget(tx_spark, cols[1]);
}
