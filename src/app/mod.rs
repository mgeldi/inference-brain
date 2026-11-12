//! The tray app (`ib app`): a desktop process that owns the supervisor and shows its state.
//!
//! `run_app` reads the app's own flags (`--no-tray`, `--autostart`, `--check-config`,
//! `--app-config`), loads the app config, takes the per-user app lock, installs the shutdown
//! handlers and starts the daemon as a child that dies with the app (`daemon_child`). With the
//! `tray` feature on Unix it then hands over to `tray::run`, the D-Bus layer; with `--no-tray`, and
//! in every build without the tray, `run_headless` owns the daemon and prints the notices to
//! stderr. Quitting the app stops the daemon. `--autostart` is what the session start hook passes:
//! the app then exits at once unless the "Start at login" toggle is on, and exits quietly (status 0)
//! when another app already holds the lock.
//!
//! The rest splits by what it owns: `config` (app.toml and its paths), `lock`, `client`, `model`
//! (what the tray shows, derived from status snapshots; pure), `menu` (the menu as data),
//! `language` and `words` (the language the menu is in, and its English and German words),
//! `desktop_window` (where the desktop window's program is and how it is started from the tray)
//! and `hibernation_settings`. `tray`, `notify` and `icons` are behind the `tray` feature, so the rest
//! builds and tests without D-Bus. Start at `run_app`.

#[cfg(test)]
mod archived_tests;
pub(crate) mod autostart;
pub(crate) mod client;
#[cfg(all(test, unix))]
mod client_wire_tests;
pub(crate) mod config;
#[cfg(all(test, unix))]
mod config_catalog_tests;
pub(crate) mod daemon_child;
#[cfg_attr(
    not(all(feature = "tray", unix)),
    expect(
        dead_code,
        reason = "only the tray app opens the window; goes away when the `tray` feature stops being optional"
    )
)]
pub(crate) mod desktop_window;
#[cfg(test)]
mod desktop_window_tests;
pub(crate) mod error;
pub(crate) mod hibernation_settings;
#[cfg(all(feature = "tray", unix))]
pub(crate) mod icons;
#[cfg_attr(
    all(not(test), not(all(feature = "tray", unix))),
    expect(
        dead_code,
        reason = "only the tray app reads the language (the desktop shell reads its locale); goes away when the `tray` feature stops being optional"
    )
)]
pub(crate) mod language;
#[cfg(all(test, unix))]
mod link_tests;
pub(crate) mod lock;
#[cfg(unix)]
pub(crate) mod login_entry;
#[cfg_attr(
    not(all(feature = "tray", unix)),
    expect(
        dead_code,
        reason = "only the tray app uses it; goes away when the `tray` feature stops being optional"
    )
)]
pub(crate) mod menu;
pub(crate) mod model;
#[cfg(all(feature = "tray", unix))]
pub(crate) mod notify;
#[cfg(test)]
mod session_guard_tests;
#[cfg(all(test, unix))]
mod state_write_tests;
#[cfg(all(feature = "tray", unix))]
pub(crate) mod tray;
#[cfg_attr(
    all(not(test), not(all(feature = "tray", unix))),
    expect(
        dead_code,
        reason = "only the tray app tells a failed login entry and its notices; goes away when the `tray` feature stops being optional"
    )
)]
pub(crate) mod words;

use crate::app::config::AppConfig;
use crate::app::daemon_child::{DaemonChild, QUIT_TIMEOUT};
use crate::app::error::AppError;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// `app [--no-tray] [--autostart] [--check-config] [--app-config PATH]`
pub(crate) fn run_app(mut args: Vec<String>) -> Result<(), AppError> {
    let autostart = crate::args::take_flag(&mut args, "--autostart");
    #[cfg_attr(
        not(all(feature = "tray", unix)),
        expect(
            unused_variables,
            reason = "a build without the tray is always headless"
        )
    )]
    let no_tray = crate::args::take_flag(&mut args, "--no-tray");
    let check_config = crate::args::take_flag(&mut args, "--check-config");
    let cfg_path = crate::args::take_option(&mut args, "--app-config")?
        .map(PathBuf::from)
        .unwrap_or_else(config::app_config_path);
    if let Some(unknown) = args.first() {
        return Err(AppError::UnknownArgument {
            argument: unknown.clone(),
        });
    }
    let cfg = AppConfig::load(&cfg_path)?;
    if check_config {
        crate::config::Config::load(&cfg.config)?;
        println!(
            "app config ok: {} (catalog {}, socket {})",
            cfg_path.display(),
            cfg.config.display(),
            cfg.socket.display()
        );
        return Ok(());
    }
    // Session start hooks call `app --autostart` unconditionally; the toggle decides.
    if autostart && !cfg.autostart {
        return Ok(());
    }
    let state_dir = config::app_state_dir();
    let _lock = match lock::acquire(&state_dir.join("app.lock")) {
        Ok(lock) => lock,
        // The session's autostart entry and a line of a compositor's own configuration may both
        // start the app: the second finds the first and has nothing to do, which is not a failure
        // (a service manager would otherwise list it as one). A start by hand keeps its refusal.
        Err(AppError::AlreadyRunning { path }) if autostart => {
            eprintln!(
                "[inference-brain app] already running (lock {}): nothing to do",
                path.display()
            );
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    crate::platform::signals::install_shutdown_handlers()?;
    let exe = std::env::current_exe().map_err(AppError::LocateBinary)?;
    let daemon = DaemonChild::start(&cfg, &exe)?;
    #[cfg(all(feature = "tray", unix))]
    if !no_tray {
        return tray::run(cfg, cfg_path, exe, daemon);
    }
    // --no-tray, and every build without the tray, owns the daemon without a tray icon.
    run_headless(daemon)
}

/// Everything the tray does except D-Bus: own the daemon until a signal says quit, and
/// report what the tray would show as notifications on stderr.
fn run_headless(mut daemon: DaemonChild) -> Result<(), AppError> {
    let mut previous: Option<crate::protocol::status::StatusDto> = None;
    let mut last_poll = crate::clock::instant_ago(POLL_INTERVAL);
    loop {
        if crate::platform::signals::SHUTDOWN.load(Ordering::SeqCst) {
            return daemon.quit(QUIT_TIMEOUT);
        }
        if last_poll.elapsed() >= POLL_INTERVAL {
            last_poll = std::time::Instant::now();
            if let Some(exit) = daemon.exited_unexpectedly() {
                return Err(exit.into_account());
            }
            // best effort: an unreachable daemon is the same as no status this poll
            let status = client::status(daemon.socket()).ok();
            if let Some(status) = &status {
                daemon.note_status(status);
            }
            for notice in model::detect_notices(&previous, &status) {
                eprintln!("[inference-brain app] {notice:?}");
            }
            let shown = model::TrayModel::from_snapshot(status.as_ref(), None, None);
            if previous.is_none() && status.is_some() {
                eprintln!("[inference-brain app] {}", shown.status_line);
            }
            previous = status;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// How often the app reads the daemon's status snapshot.
pub(crate) const POLL_INTERVAL: Duration = Duration::from_secs(1);
