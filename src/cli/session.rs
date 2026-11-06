//! The one-shot terminal UI session: `ib` with no arguments attaches to a running daemon, or hosts
//! one for as long as the session lasts.
use super::error::CliError;
use crate::config::Config;
use crate::daemon::error::DaemonError;
use crate::daemon::options::one_shot_daemon_options;
use crate::daemon::run_daemon;
use crate::platform::paths::{default_last_model_file, default_log_dir, default_socket_path};
use crate::protocol::client::ControlClient;
use crate::tui;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub(super) fn run_one_shot_tui_session(
    config: Config,
    config_path: PathBuf,
) -> Result<(), CliError> {
    let socket = default_socket_path();
    if ControlClient::new(&socket).ping() {
        return Ok(tui::run(&socket)?);
    }

    let shutdown_requested = Arc::new(AtomicBool::new(false));
    let daemon_shutdown = Arc::clone(&shutdown_requested);
    let options = one_shot_daemon_options(
        socket.clone(),
        config_path,
        default_last_model_file(),
        default_log_dir(),
    );
    let daemon_handle = thread::spawn(move || run_daemon(config, options, &daemon_shutdown));

    if let Err(error) = wait_for_daemon_ready(&socket, Duration::from_secs(5)) {
        shutdown_requested.store(true, Ordering::SeqCst);
        let daemon_result = join_daemon(daemon_handle);
        return match daemon_result {
            Ok(()) => Err(error),
            Err(daemon_error) => Err(CliError::Both {
                first: Box::new(error),
                second: Box::new(daemon_error),
            }),
        };
    }

    let tui_result = tui::run(&socket).map_err(CliError::from);
    let shutdown_error = request_daemon_shutdown(&socket).err();
    shutdown_requested.store(true, Ordering::SeqCst);
    let daemon_result = join_daemon(daemon_handle);

    tui_result?;
    daemon_result?;
    if let Some(error) = shutdown_error {
        eprintln!("[inference-brain] shutdown request failed: {error}");
    }
    Ok(())
}

pub(super) fn wait_for_daemon_ready(socket: &Path, timeout: Duration) -> Result<(), CliError> {
    let started_at = Instant::now();
    while started_at.elapsed() < timeout {
        if ControlClient::new(socket).ping() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err(CliError::DaemonNotReady {
        socket: socket.to_path_buf(),
    })
}

/// How long `ib shutdown` waits for the daemon's answer. The daemon may stop its model
/// before it answers, and that can take far longer than a tray's quick request.
pub(super) const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(120);

pub(super) fn request_daemon_shutdown(socket: &Path) -> Result<(), CliError> {
    request_daemon_shutdown_within(socket, SHUTDOWN_TIMEOUT)
}

pub(super) fn request_daemon_shutdown_within(
    socket: &Path,
    timeout: Duration,
) -> Result<(), CliError> {
    ControlClient::new(socket)
        .shutdown(timeout)
        .map_err(CliError::quoted)
}

pub(super) fn join_daemon(handle: JoinHandle<Result<(), DaemonError>>) -> Result<(), CliError> {
    handle
        .join()
        .map_err(|_| CliError::DaemonThreadPanicked)?
        .map_err(CliError::from)
}
