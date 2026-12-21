use std::path::Path;

use syspulse::config::{Config, ConfigOverrides};
use syspulse::errors::ConfigError;

#[test]
fn default_config_is_valid_and_calculates_history_capacity() {
    let cfg = Config::default();
    assert!(cfg.validate().is_ok());
    assert_eq!(cfg.monitoring.refresh_interval_ms, 1000);
    assert_eq!(cfg.monitoring.history_duration_seconds, 300);
    assert_eq!(cfg.history_capacity(), 300);
}

#[test]
fn partial_toml_merges_with_defaults() {
    let raw = r#"
[monitoring]
refresh_interval_ms = 500

[alerts]
cpu_threshold = 75.0
"#;
    let cfg = Config::from_toml_str(raw, Path::new("test.toml")).expect("valid partial config");
    assert_eq!(cfg.monitoring.refresh_interval_ms, 500);
    assert_eq!(cfg.monitoring.history_duration_seconds, 300);
    assert_eq!(cfg.alerts.cpu_threshold, 75.0);
    assert_eq!(cfg.alerts.memory_threshold, 90.0);
    assert_eq!(cfg.history_capacity(), 600);
}

#[test]
fn unknown_fields_and_out_of_range_values_return_helpful_errors() {
    let typo_toml = r#"
[alerts]
cpu_threshhold = 80.0
"#;
    let err = Config::from_toml_str(typo_toml, Path::new("typo.toml")).unwrap_err();
    assert!(matches!(err, ConfigError::Parse { .. }));

    let too_fast = r#"
[monitoring]
refresh_interval_ms = 50
"#;
    let err = Config::from_toml_str(too_fast, Path::new("fast.toml")).unwrap_err();
    match err {
        ConfigError::Validation { field, .. } => {
            assert_eq!(field, "monitoring.refresh_interval_ms");
        }
        other => panic!("unexpected error variant: {other:?}"),
    }

    let bad_threshold = r#"
[alerts]
memory_threshold = 120.0
"#;
    let err = Config::from_toml_str(bad_threshold, Path::new("bad.toml")).unwrap_err();
    assert!(matches!(err, ConfigError::Validation { .. }));
}

#[test]
fn cli_overrides_apply_and_validate() {
    let mut cfg = Config::default();
    let overrides = ConfigOverrides {
        refresh_interval_ms: Some(250),
        compact_mode: Some(true),
        show_colors: Some(false),
        ..Default::default()
    };
    cfg.apply_overrides(&overrides).expect("valid overrides");
    assert_eq!(cfg.monitoring.refresh_interval_ms, 250);
    assert!(cfg.display.compact_mode);
    assert!(!cfg.display.show_colors);

    let invalid_overrides = ConfigOverrides {
        cpu_threshold: Some(0.0),
        ..Default::default()
    };
    assert!(cfg.apply_overrides(&invalid_overrides).is_err());
}

#[test]
fn missing_explicit_config_file_returns_io_error() {
    let err = Config::load_with_discovery(Some(Path::new("/nonexistent/syspulse-missing.toml")))
        .unwrap_err();
    assert!(matches!(err, ConfigError::Io { .. }));
}
