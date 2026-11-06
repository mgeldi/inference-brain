use crate::cli::help::HELP_TEXT;
use crate::cli::{InvocationMode, control_read_path, invocation_mode};

#[test]
fn no_args_select_one_shot_tui_session() {
    assert_eq!(invocation_mode(&[]), InvocationMode::OneShotTui);
}

#[test]
fn help_args_keep_printing_usage() {
    for args in [
        vec!["--help".to_string()],
        vec!["-h".to_string()],
        vec!["help".to_string()],
    ] {
        assert_eq!(invocation_mode(&args), InvocationMode::Help);
    }
}

/// T-043: `ib gateway token` is a listed operator command. It reads the OS keyring directly:
/// not a control-socket read, not a catalog load. The keyring's patience and the value's
/// single sanctioned door are pinned at their source (`daemon::gateway_token_tests`).
#[test]
fn gateway_token_is_a_listed_operator_command() {
    assert!(HELP_TEXT.contains("ib gateway token"));
    assert!(control_read_path("gateway").is_none());
}

#[test]
fn telemetry_cli_read_and_help_are_explicit() {
    assert_eq!(control_read_path("telemetry"), Some("/telemetry"));
    assert_eq!(control_read_path("stats"), Some("/stats"));
    assert!(HELP_TEXT.contains("ib telemetry"));
}

#[test]
fn version_args_print_the_version_and_read_no_catalog() {
    for arg in ["version", "--version", "-V"] {
        assert_eq!(invocation_mode(&[arg.to_string()]), InvocationMode::Version);
    }
}
