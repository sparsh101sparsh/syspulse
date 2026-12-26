pub mod cpu;
pub mod disks;
pub mod memory;
pub mod network;
pub mod overview;
pub mod processes;
pub mod terminal;

use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Tabs, Wrap};
use ratatui::Frame;

use crate::app::{AppState, AppView, InputMode};

/// Restrained color palette derived from `DisplayConfig::show_colors`.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub accent: Style,
    pub ok: Style,
    pub warn: Style,
    pub crit: Style,
    pub muted: Style,
    pub selected: Style,
    pub header: Style,
    pub border: Style,
}

impl Theme {
    pub fn from_colors(show_colors: bool) -> Self {
        if show_colors {
            Self {
                accent: Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                ok: Style::default().fg(Color::Green),
                warn: Style::default().fg(Color::Yellow),
                crit: Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                muted: Style::default().fg(Color::DarkGray),
                selected: Style::default()
                    .bg(Color::DarkGray)
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
                header: Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
                border: Style::default().fg(Color::Gray),
            }
        } else {
            Self {
                accent: Style::default().add_modifier(Modifier::BOLD),
                ok: Style::default(),
                warn: Style::default().add_modifier(Modifier::BOLD),
                crit: Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                muted: Style::default(),
                selected: Style::default().add_modifier(Modifier::REVERSED),
                header: Style::default().add_modifier(Modifier::BOLD),
                border: Style::default(),
            }
        }
    }

    pub fn style_for_percent(self, percent: f64, threshold: f64) -> Style {
        if percent >= threshold {
            self.crit
        } else if percent >= (threshold * 0.8).max(70.0) {
            self.warn
        } else {
            self.ok
        }
    }
}

/// Top-level frame renderer.
pub fn draw(frame: &mut Frame, state: &AppState) {
    let area = frame.area();
    if area.width < 20 || area.height < 8 {
        let msg = Paragraph::new("Terminal too small for SysPulse")
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true });
        frame.render_widget(msg, area);
        return;
    }

    let theme = Theme::from_colors(state.config.display.show_colors);
    let compact = state.config.display.compact_mode || area.height < 24;

    let header_height = if compact { 2 } else { 3 };
    let footer_height = if compact { 1 } else { 2 };

    let layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_height),
            Constraint::Min(4),
            Constraint::Length(footer_height),
        ])
        .split(area);

    render_header(frame, layout[0], state, theme, compact);
    render_body(frame, layout[1], state, theme);
    render_footer(frame, layout[2], state, theme, compact);

    match &state.input_mode {
        InputMode::Help => render_help_modal(frame, area, theme),
        InputMode::ConfirmKill { pid, name } => {
            render_confirm_kill_modal(frame, area, *pid, name, theme);
        }
        InputMode::ExportPrompt => render_export_modal(frame, area, theme),
        _ => {}
    }
}

fn render_header(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    theme: Theme,
    compact: bool,
) {
    let titles: Vec<Line> = AppView::ALL
        .iter()
        .map(|v| Line::from(Span::raw(v.title())))
        .collect();

    let alert_count = state.aggregator.alerts.active_alerts().len();
    let right_meta = if alert_count > 0 {
        format!(
            "SysPulse v{} | Win: {} | {}ms | ! {} ALERT(S)",
            env!("CARGO_PKG_VERSION"),
            state.time_window.label(),
            state.config.monitoring.refresh_interval_ms,
            alert_count
        )
    } else {
        format!(
            "SysPulse v{} | Win: {} | {}ms",
            env!("CARGO_PKG_VERSION"),
            state.time_window.label(),
            state.config.monitoring.refresh_interval_ms
        )
    };

    let block = if compact {
        Block::default().borders(Borders::BOTTOM).border_style(theme.border)
    } else {
        Block::default()
            .borders(Borders::ALL)
            .border_style(theme.border)
            .title(Span::styled(format!(" {right_meta} "), if alert_count > 0 { theme.crit } else { theme.accent }))
    };

    let tabs = Tabs::new(titles)
        .block(block)
        .select(state.active_view.index())
        .style(theme.muted)
        .highlight_style(theme.accent);

    frame.render_widget(tabs, area);
}

fn render_body(frame: &mut Frame, area: Rect, state: &AppState, theme: Theme) {
    let Some(snapshot) = state.latest_snapshot() else {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(theme.border)
            .title(" Initializing ");
        let p = Paragraph::new("Collecting initial OS metrics...")
            .block(block)
            .alignment(Alignment::Center);
        frame.render_widget(p, area);
        return;
    };

    match state.active_view {
        AppView::Overview => overview::render(frame, area, state, snapshot, theme),
        AppView::Processes => processes::render(frame, area, state, snapshot, theme),
        AppView::Cpu => cpu::render(frame, area, state, snapshot, theme),
        AppView::Memory => memory::render(frame, area, state, snapshot, theme),
        AppView::Disks => disks::render(frame, area, state, snapshot, theme),
        AppView::Network => network::render(frame, area, state, snapshot, theme),
    }
}

fn render_footer(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    theme: Theme,
    compact: bool,
) {
    let view_hints = match state.active_view {
        AppView::Processes => {
            "1-6 Views | / Search | s/S Sort | f Filter | Enter Details | x/K Kill | c Copy PID | w Window | e Export | ? Help | q Quit"
        }
        AppView::Disks => {
            "1-6 Views | / Filter | v Toggle RO | j/k Select | w Window | r Refresh | e Export | ? Help | q Quit"
        }
        AppView::Network => {
            "1-6 Views | / Filter | l Toggle Loopback | j/k Select | w Window | r Refresh | e Export | ? Help | q Quit"
        }
        _ => "1-6 Views | Tab Switch | / Search | w Window | r Refresh | e Export | ? Help | q Quit",
    };

    let status_line = if let Some(notice) = state.active_status() {
        Line::from(vec![
            Span::styled("Status: ", theme.muted),
            Span::styled(
                notice.text.as_str(),
                if notice.is_error { theme.crit } else { theme.ok },
            ),
        ])
    } else {
        Line::from(Span::styled(view_hints, theme.muted))
    };

    if compact {
        frame.render_widget(Paragraph::new(status_line), area);
    } else {
        let lines = if state.active_status().is_some() {
            vec![status_line, Line::from(Span::styled(view_hints, theme.muted))]
        } else {
            vec![Line::from(Span::styled(view_hints, theme.muted))]
        };
        frame.render_widget(
            Paragraph::new(lines).block(Block::default().borders(Borders::TOP).border_style(theme.border)),
            area,
        );
    }
}

fn render_help_modal(frame: &mut Frame, area: Rect, theme: Theme) {
    let modal = centered_rect(72, 74, area);
    frame.render_widget(Clear, modal);
    let lines = vec![
        Line::from(Span::styled("Navigation", theme.accent)),
        Line::from("  1..6, Tab / Shift+Tab    Switch between Overview, Processes, CPU, Memory, Disks, Network"),
        Line::from("  j / k, Up / Down         Move selection in tables (PageUp / PageDown for 10 rows)"),
        Line::from(""),
        Line::from(Span::styled("Process Controls (View 2)", theme.accent)),
        Line::from("  /                        Search by process name or PID (Esc clears)"),
        Line::from("  s / S                    Cycle sort column / toggle Ascending or Descending"),
        Line::from("  f                        Cycle process status filter"),
        Line::from("  Enter / d                Toggle process details & resource history panel"),
        Line::from("  c                        Copy selected PID to terminal clipboard (OSC 52)"),
        Line::from("  x / K                    Send SIGTERM to selected process (requires confirmation)"),
        Line::from(""),
        Line::from(Span::styled("General", theme.accent)),
        Line::from("  w                        Cycle history window (30s -> 1m -> 5m -> All)"),
        Line::from("  r                        Force immediate metric refresh"),
        Line::from("  e                        Export diagnostic snapshot (JSON or Text)"),
        Line::from("  ? / Esc / q              Close help / quit"),
    ];

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.accent)
                .title(" SysPulse Keyboard Controls (Esc to close) "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, modal);
}

fn render_confirm_kill_modal(
    frame: &mut Frame,
    area: Rect,
    pid: u32,
    name: &str,
    theme: Theme,
) {
    let modal = centered_rect(55, 28, area);
    frame.render_widget(Clear, modal);
    let lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("Send SIGTERM to '{name}' (PID {pid})?"),
            theme.crit,
        )),
        Line::from(""),
        Line::from("OS permissions are enforced; termination may fail for privileged processes."),
        Line::from(""),
        Line::from(Span::styled("Press [y] to confirm, or any other key to cancel.", theme.header)),
    ];

    let widget = Paragraph::new(lines)
        .alignment(Alignment::Center)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.crit)
                .title(" Confirm Process Termination "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, modal);
}

fn render_export_modal(frame: &mut Frame, area: Rect, theme: Theme) {
    let modal = centered_rect(50, 28, area);
    frame.render_widget(Clear, modal);
    let lines = vec![
        Line::from(""),
        Line::from(Span::styled("Choose report export format:", theme.header)),
        Line::from(""),
        Line::from("  [1 / j]  JSON report  (syspulse-report-<timestamp>.json)"),
        Line::from("  [2 / t]  Text report  (syspulse-report-<timestamp>.txt)"),
        Line::from("  [Esc]    Cancel"),
    ];

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.accent)
                .title(" Export System Snapshot "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, modal);
}

/// Renders a clean ASCII/Unicode progress bar like `[██████░░░░░░░░]`.
pub fn format_meter(percent: f64, width: usize) -> String {
    let width = width.max(4);
    let clamped = if percent.is_finite() {
        percent.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let filled = ((clamped / 100.0) * width as f64).round() as usize;
    let filled = filled.min(width);
    let empty = width.saturating_sub(filled);
    format!("[{}{}]", "█".repeat(filled), "░".repeat(empty))
}

pub fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}
