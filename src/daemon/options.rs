//! What a daemon needs to start: where it listens and which files it reads and writes.
//!
//! The places a daemon takes when told none — the socket, the last-model file, the log
//! directory — are the person's own, and a test process is refused them
//! (`refuse_in_test_process` in the resolvers they live in): a test of these options names them
//! explicitly, in its arguments or its parameters.

use crate::args::{ArgsError, take_flag, take_option};
use crate::platform::paths::{default_last_model_file, default_log_dir, default_socket_path};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub(crate) struct DaemonOptions {
    pub(crate) socket: PathBuf,
    pub(crate) config_path: Option<PathBuf>,
    pub(crate) last_model_file: Option<PathBuf>,
    pub(crate) log_dir: Option<PathBuf>,
    pub(crate) terminal_output: bool,
    /// Start without a model (and without the legacy approval sidecar).
    pub(crate) idle: bool,
    /// Point standard error at the null device once the daemon serves (`--release-stderr`): the
    /// app that started it pipes the stream to learn why a start failed, and must not be waited on
    /// after that.
    pub(crate) release_stderr: bool,
}

pub(crate) fn daemon_options(
    args: &mut Vec<String>,
    config_path: PathBuf,
) -> Result<DaemonOptions, ArgsError> {
    let socket = take_option(args, "--socket")?
        .map(PathBuf::from)
        .unwrap_or_else(default_socket_path);
    let last_model_file = take_option(args, "--last-model-file")?
        .map(PathBuf::from)
        .or_else(default_last_model_file);
    let log_dir = take_option(args, "--log-dir")?
        .map(PathBuf::from)
        .or_else(default_log_dir);
    let idle = take_flag(args, "--idle");
    let release_stderr = take_flag(args, "--release-stderr");
    Ok(DaemonOptions {
        socket,
        config_path: Some(config_path),
        last_model_file,
        log_dir,
        terminal_output: true,
        idle,
        release_stderr,
    })
}

/// The options of the one-shot session's daemon: the socket and the catalog are given, and the
/// last-model file and the log directory are what the process takes when told none.
pub(crate) fn one_shot_daemon_options(
    socket: PathBuf,
    config_path: PathBuf,
    last_model_file: Option<PathBuf>,
    log_dir: Option<PathBuf>,
) -> DaemonOptions {
    DaemonOptions {
        socket,
        config_path: Some(config_path),
        last_model_file,
        log_dir,
        terminal_output: false,
        idle: false,
        release_stderr: false,
    }
}
