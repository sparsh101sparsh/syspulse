use std::path::PathBuf;
use thiserror::Error;

/// Top-level error type for SysPulse operations.
#[derive(Debug, Error)]
pub enum SysPulseError {
    #[error("configuration error: {0}")]
    Config(#[from] ConfigError),

    #[error("metrics collection error: {0}")]
    Collector(#[from] CollectorError),

    #[error("report export error: {0}")]
    Export(#[from] ExportError),

    #[error("terminal error: {0}")]
    Terminal(#[from] TerminalError),

    #[error("process control error: {0}")]
    Process(#[from] ProcessActionError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Errors arising from loading, parsing, or validating configuration files and CLI overrides.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read config file '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse TOML config '{path}': {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },

    #[error("invalid configuration value for '{field}' ({value}): {reason}")]
    Validation {
        field: String,
        value: String,
        reason: String,
    },
}

/// Errors produced by system metrics collectors or background collector communication.
#[derive(Debug, Error)]
pub enum CollectorError {
    #[error("system metric unavailable: {0}")]
    Unavailable(String),

    #[error("failed to spawn collector thread: {0}")]
    Spawn(#[from] std::io::Error),

    #[error("collector thread stopped unexpectedly")]
    ChannelClosed,
}

/// Errors produced when formatting or writing exported reports.
#[derive(Debug, Error)]
pub enum ExportError {
    #[error("failed to write export to '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to serialize JSON report: {0}")]
    SerializeJson(#[from] serde_json::Error),

    #[error("unsupported export format '{0}' (expected 'json' or 'text')")]
    InvalidFormat(String),
}

/// Errors produced during terminal setup, event polling, or frame drawing.
#[derive(Debug, Error)]
pub enum TerminalError {
    #[error("failed to initialize or restore terminal: {0}")]
    Setup(std::io::Error),

    #[error("failed to draw terminal frame: {0}")]
    Render(std::io::Error),

    #[error("failed to poll terminal input events: {0}")]
    EventPoll(std::io::Error),
}

/// Errors produced when inspecting or signaling a process.
#[derive(Debug, Error)]
pub enum ProcessActionError {
    #[error("process {pid} no longer exists")]
    NotFound { pid: u32 },

    #[error("permission denied when signaling process {pid}")]
    PermissionDenied { pid: u32 },

    #[error("failed to send signal to process {pid}: {reason}")]
    SignalFailed { pid: u32, reason: String },
}

pub type Result<T> = std::result::Result<T, SysPulseError>;
