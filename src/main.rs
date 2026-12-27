use std::fs::OpenOptions;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use tracing::{debug, error, info};
use tracing_subscriber::EnvFilter;

use syspulse::app::{AppAction, AppState};
use syspulse::cli::{Cli, Command, ExportArgs};
use syspulse::collectors::SystemCollector;
use syspulse::config::Config;
use syspulse::errors::{Result, TerminalError};
use syspulse::events::{poll_input_event, CollectorHandle, TerminalInput};
use syspulse::export::{render_report_string, write_report_file, ExportFormat};
use syspulse::metrics::aggregator::MetricsAggregator;
use syspulse::ui;
use syspulse::ui::terminal::{copy_osc52, TerminalGuard};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("syspulse error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    init_tracing(cli.log_file.as_deref())?;

    let (mut config, config_path) = Config::load_with_discovery(cli.config.as_deref())?;
    let overrides = cli.to_overrides();
    config.apply_overrides(&overrides)?;

    if let Some(path) = &config_path {
        info!(path = %path.display(), "loaded configuration file");
    } else {
        info!("using default configuration");
    }

    match cli.command {
        Some(Command::CheckConfig) => {
            println!("Configuration valid.");
            if let Some(path) = config_path {
                println!("Source: {}", path.display());
            } else {
                println!("Source: built-in defaults");
            }
            println!(
                "refresh_interval_ms={}, history_duration_seconds={}, max_processes={}",
                config.monitoring.refresh_interval_ms,
                config.monitoring.history_duration_seconds,
                config.monitoring.max_processes
            );
            Ok(())
        }
        Some(Command::Export(args)) => run_export(&config, &args),
        None => run_tui(config),
    }
}

fn run_export(config: &Config, args: &ExportArgs) -> Result<()> {
    let format = ExportFormat::parse(&args.format)?;

    let mut collector = SystemCollector::new();
    // Wait for MINIMUM_CPU_UPDATE_INTERVAL so CPU% and network transfer rates reflect real deltas.
    collector.ensure_warmup();
    let snapshot = collector.collect_snapshot(config.monitoring.max_processes);

    let mut aggregator = MetricsAggregator::new(config);
    let _ = aggregator.ingest(snapshot.clone());
    let active = aggregator.alerts.active_alerts();
    let history = aggregator.alerts.history();

    let output_is_stdout = args
        .output
        .as_ref()
        .map(|p| p.as_os_str() == "-")
        .unwrap_or(true);

    if output_is_stdout {
        let rendered = render_report_string(
            &snapshot,
            &active,
            &history,
            config.monitoring.max_processes,
            format,
        )?;
        println!("{rendered}");
    } else if let Some(path) = &args.output {
        write_report_file(
            &snapshot,
            &active,
            &history,
            config.monitoring.max_processes,
            format,
            path,
        )?;
        println!("Report written to {}", path.display());
    }

    Ok(())
}

fn run_tui(config: Config) -> Result<()> {
    let refresh_interval = Duration::from_millis(config.monitoring.refresh_interval_ms);
    let max_processes = config.monitoring.max_processes;

    let mut guard = TerminalGuard::enter()?;
    let collector = CollectorHandle::spawn(refresh_interval, max_processes)?;
    let mut state = AppState::new(config);

    // Draw initial frame immediately while the background collector completes warmup.
    guard
        .terminal_mut()
        .draw(|frame| ui::draw(frame, &state))
        .map_err(TerminalError::Render)?;

    let poll_interval = Duration::from_millis(80);

    while !state.should_quit {
        let mut dirty = false;

        for event in collector.drain_events() {
            state.apply_collector_event(event);
            dirty = true;
        }

        if let Some(input) = poll_input_event(poll_interval)? {
            dirty = true;
            if let TerminalInput::Key(key) = input {
                match state.handle_key_event(key) {
                    AppAction::None => {}
                    AppAction::Quit => break,
                    AppAction::RefreshNow => collector.request_refresh(),
                    AppAction::TerminateProcess(pid) => collector.request_terminate(pid),
                    AppAction::CopyToClipboard(text) => {
                        if let Err(err) = copy_osc52(&text) {
                            debug!(%err, "failed to emit OSC 52 clipboard sequence");
                            state.set_status(format!("Clipboard copy failed: {err}"), true);
                        }
                    }
                }
            }
        }

        if dirty {
            guard
                .terminal_mut()
                .draw(|frame| ui::draw(frame, &state))
                .map_err(TerminalError::Render)?;
        }
    }

    Ok(())
}

fn init_tracing(log_file: Option<&Path>) -> Result<()> {
    let Some(path) = log_file else {
        return Ok(());
    };

    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    if let Err(err) = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(file)
        .with_ansi(false)
        .try_init()
    {
        error!(%err, "failed to initialize tracing subscriber");
    }

    Ok(())
}
