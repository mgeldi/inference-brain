//! The Inference Brain desktop shell: one Tauri window around the React front end of `desktop/ui`.
//!
//! The crate is a thin shell (style rule 13). The window, its tray, and the commands the front end
//! calls are wired here; the logic behind them is the `inference_brain` library's `desktop` module,
//! and a wrapper that grows a branch moves there. Start at [`run`], then [`shell::Shell`], which is
//! the one object that holds the core, the door to the window, the clipboard of the token door and
//! the tray.
//!
//! The front end never talks to the daemon and loads nothing from the network: the content security
//! policy and the capability file in this crate allow IPC with this app and nothing else
//! (`tests/test_desktop_config.py` pins both, and the command table of `commands/mod.rs`).
//!
//! What the shell owns, in one list:
//!
//! - the flags of the run ([`Flags`]): `--attach-only`, `--autostart`, `--no-window`,
//!   `--app-config PATH`;
//! - the render policy, applied on this thread before any other starts ([`render_environment`]);
//! - one [`DesktopCore`], which owns the daemon and the `app.lock` (AD-4), and a second start of the
//!   program is turned to the first window by the single-instance plugin. A start that finds the
//!   tray app (`ib app`) holding the lock with its daemon answering is that tray's **window only**
//!   ([`DesktopCore::window_only`]): it builds no tray icon, owns nothing, and the process ends
//!   when the window closes while the tray app and its daemon run on;
//! - the window: closing it hides it (also while a stop runs) by destroying the webview, which a
//!   show builds again on the page it closed on (T-09M: the hidden state is the tray and nothing
//!   else), the events of its focus and visibility set the poller's pace, an exit request waits for
//!   a stop that has begun, and a page that never paints is reported (`window`);
//! - the tray: the state of the daemon as an icon, a tooltip and a menu (`tray`), with the words of
//!   one table in two languages (`text`);
//! - the stop of the daemon, on a thread of its own, counted out to the window in seconds;
//! - the token door: three commands, and the value only ever in the clipboard (for thirty seconds,
//!   `clipboard`) or in one reply (AD-3; the library's `token_tests` plant a canary in a keyring
//!   and search every event and error, and `commands/core_tests.rs` runs the command table against
//!   a fake core that plants one and shows it leaves by `token_reveal` alone).
//!
//! The test build of this crate repeats the library's one crate-level allowance
//! `#![cfg_attr(test, allow(clippy::too_many_lines))]`: the tables a test walks are one row per
//! case, with no logic between them (`docs/development/style.md`, rule 10).
//!
//! No std mutex is taken in this crate: the shared state is atomics and [`std::sync::OnceLock`],
//! because `std::sync::Mutex::lock` is forbidden by the workspace lints (rule 2).
//!
//! A build without the `custom-protocol` feature loads the front end from a dev server on a
//! loopback port and treats that origin as local, with every command granted, so it is refused for
//! a release profile: see the `compile_error!` below.

// Rule 10: a test's table is one row per case. The library carries the same line at its root.
#![cfg_attr(test, allow(clippy::too_many_lines))]

// A release profile without the embedded front end would load the dev server's origin as local.
#[cfg(all(not(debug_assertions), not(feature = "custom-protocol")))]
compile_error!(
    "a release build of the desktop shell needs the `custom-protocol` feature: without it the \
     binary loads the front end from the dev server on 127.0.0.1:1420, an origin any local \
     process can serve, and grants it every command (docs/development.md, \"The shell and the \
     daemon\")"
);

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use inference_brain::desktop::{DesktopCore, DesktopOptions, EventSink};
use tauri::{AppHandle, Manager, RunEvent, Runtime, WindowEvent, Wry};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

/// Says a line on standard error and in the shell's log file (`desktop.log` in the log folder, the
/// one the window's "Logs" button opens): what `eprintln!` was for, written where a person can find
/// it. The format is `format!`'s. Before the core has said where the folder is, the line waits for it.
macro_rules! say {
    ($($arg:tt)*) => {
        inference_brain::desktop::shell_log::note(&format!($($arg)*))
    };
}

pub(crate) mod clipboard;
pub(crate) mod commands;
pub(crate) mod doors;
pub(crate) mod nav;
#[cfg(target_os = "linux")]
pub(crate) mod notify;
pub(crate) mod shell;
pub(crate) mod startup;
pub(crate) mod text;
pub(crate) mod told;
pub(crate) mod tray;
pub(crate) mod webkit;
pub(crate) mod webview;
pub(crate) mod window;
pub(crate) mod worker;

#[cfg(test)]
mod clipboard_tests;
#[cfg(test)]
mod door_fixture_tests;
#[cfg(test)]
mod doors_tests;
#[cfg(test)]
mod lib_tests;
#[cfg(test)]
mod nav_tests;
#[cfg(all(test, target_os = "linux"))]
mod notify_tests;
#[cfg(test)]
mod shell_tests;
#[cfg(test)]
mod startup_tests;
#[cfg(test)]
mod text_tests;
#[cfg(test)]
mod told_tests;
#[cfg(test)]
mod tray_tests;
#[cfg(test)]
mod webview_tests;
#[cfg(test)]
mod window_only_tests;
#[cfg(test)]
mod window_tests;
#[cfg(test)]
mod worker_tests;

/// The label of the window the shell owns, as `tauri.conf.json` names it.
pub const MAIN_WINDOW: &str = "main";
/// The channel the seconds of a stop are counted out on: the shell's own, not the core's.
pub const QUIT_PROGRESS: &str = "ib://quit-progress";
/// The channel the tray's Quit asks the window on while a setup is under way: the bytes
/// it has so far. The window's answer is its own Quit.
pub const QUIT_ASK: &str = "ib://quit-ask";

use crate::clipboard::{Clipboard, TokenClipboard};
use crate::commands::{Shared, ShellError};
use crate::doors::{AppBoard, Sink, WindowDoor};
use crate::shell::Shell;
use crate::startup::Leave;
use crate::window::{Door, ExitCause, Lifecycle, WindowFact};
use inference_brain::desktop::prefs::session_locale;

/// The flags of one run of the shell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Flags {
    /// Never start a daemon: attach to one that answers. The smoke and the gate run the shell so.
    pub attach_only: bool,
    /// The session started us: obey the "Start at login" toggle and leave when it is off, and
    /// wait in the tray without opening the window.
    pub autostart: bool,
    /// No window: the tray only, which is how a session with no display is tested.
    pub no_window: bool,
    /// The `app.toml` to run on, `--app-config PATH`: the one the tray app runs on when it opens
    /// this window, so the window reads the daemon of that tray.
    pub app_config: Option<PathBuf>,
}

impl Flags {
    /// The flags of a run, from the words after the program name. A flag of another program — the
    /// tray app's `--no-tray`, say — is refused by name, not ignored: a start that cannot mean
    /// anything stops there.
    pub(crate) fn from_args(args: Vec<String>) -> Result<Self, ShellError> {
        let mut flags = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--attach-only" => flags.attach_only = true,
                "--autostart" => flags.autostart = true,
                "--no-window" => flags.no_window = true,
                "--app-config" => {
                    let path = args
                        .next()
                        .ok_or(ShellError::MissingValue { argument: arg })?;
                    flags.app_config = Some(PathBuf::from(path));
                }
                other => {
                    return Err(ShellError::UnknownArgument {
                        argument: other.to_string(),
                    });
                }
            }
        }
        Ok(flags)
    }

    /// The words the core is started with.
    fn options(&self) -> DesktopOptions {
        DesktopOptions {
            attach_only: self.attach_only,
            autostart_launch: self.autostart,
            app_config: self.app_config.clone(),
            ..DesktopOptions::default()
        }
    }
}

/// The variable WebKitGTK reads to leave the DMABUF renderer alone; `docs/configuration.md` names it
/// as the escape hatch of a blank window.
pub const DMABUF_VARIABLE: &str = inference_brain::desktop::DMABUF_ENV;
/// The variable WebKitGTK reads to composite on the CPU: the shell asks for that wherever the NVIDIA
/// driver holds the card, so the window takes nothing from the model's memory.
pub const COMPOSITING_VARIABLE: &str = inference_brain::desktop::COMPOSITING_ENV;
/// The project's own switch that forces the safe render path.
pub const SAFE_RENDER_VARIABLE: &str = inference_brain::desktop::SAFE_RENDER_ENV;

/// Opens the main window and runs the event loop until the app exits.
///
/// A flag the shell does not know, or a webview that cannot be built, is printed once to standard
/// error and ends the process with a failure status. A start the core refuses — the lock held by
/// the tray app, a foreign owner of the socket, a missing control binary — is told to the owner
/// (a dialog and a notification, `startup`) before the process leaves with a failure status; a
/// session start that the "Start at login" toggle refuses is a plain exit, status 0.
pub fn run() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match Flags::from_args(args) {
        Ok(flags) => start(flags),
        Err(error) => {
            say!("inference-brain: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The parts `setup` arms with the toolkit's handle once it is up.
struct Parts {
    door: Arc<WindowDoor<Wry>>,
    board: Arc<AppBoard<Wry>>,
    sink: Arc<Sink>,
    shell: Arc<Shell>,
    flags: Flags,
}

/// The whole start: the render policy first, on this thread, then the app.
fn start(flags: Flags) -> ExitCode {
    apply_render_policy();
    if let Err(error) = inference_brain::desktop::install_shutdown_handlers() {
        say!("inference-brain: no signal handler for a session that ends: {error}");
    }
    let lifecycle = Arc::new(Lifecycle::default());
    let door = Arc::new(WindowDoor::<Wry>::new(Arc::clone(&lifecycle)));
    let board = Arc::new(AppBoard::<Wry>::default());
    let clipboard = Arc::new(Clipboard::new(Arc::clone(&board)));
    let shell = Shell::new(
        Arc::clone(&door) as Arc<dyn Door>,
        clipboard as Arc<dyn TokenClipboard>,
        lifecycle,
        session_locale(),
    );
    let sink = Arc::new(Sink::default());
    sink.arm(&shell);
    let parts = Parts {
        door: Arc::clone(&door),
        board,
        sink,
        shell: Arc::clone(&shell),
        flags,
    };
    let builder = tauri::Builder::<Wry>::default()
        .plugin(tauri_plugin_single_instance::init(focus_the_first))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(nav::guard())
        .invoke_handler(commands::handlers())
        .on_window_event(on_window(door))
        .manage(Arc::clone(&shell) as Shared)
        .manage(shell)
        .setup(setup(parts));
    match builder.build(tauri::generate_context!()) {
        Ok(app) => {
            app.run(|app, event| leaving(app, &event));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say!("inference-brain: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The render policy, applied where it is sound: the first thread of the process, before the
/// toolkit starts any other. The decision is one line on standard error, whatever it is; a refusal
/// (this is too late) says why.
fn apply_render_policy() {
    match inference_brain::desktop::apply_webkit_render_environment() {
        Ok(decision) => say!("inference-brain: {}", decision.line()),
        Err(error) => {
            say!("inference-brain: the render policy was not applied: {error}");
        }
    }
}

/// A second launch of the program: the first window is shown and focused (and the poller told, so
/// it keeps the pace of a window that is on screen), and the second process leaves. The `app.lock`
/// the core takes is the hard guard behind this (AD-4).
fn focus_the_first(app: &AppHandle, _argv: Vec<String>, _cwd: String) {
    if let Some(shell) = app.try_state::<Arc<Shell>>() {
        shell.show_main();
    }
}

/// Everything that happens once the toolkit is up: the doors are armed with the app handle, the core
/// is started, the tray is built, and the window is shown — unless the run asked for no window. It
/// never fails: a start that cannot go on is told to the owner and ends the process with the
/// status its outcome names (`startup`), because the toolkit answers an error of `setup` with a
/// panic that nobody sees.
fn setup(
    parts: Parts,
) -> impl FnOnce(&mut tauri::App<Wry>) -> Result<(), Box<dyn std::error::Error>> {
    move |app| {
        let handle = app.handle().clone();
        parts.door.arm(&parts.shell, &handle);
        parts.board.arm(&handle);
        parts.shell.set_flags(parts.flags.clone());
        if let Err(leave) = boot(&handle, &parts) {
            leave_with(&handle, &parts.shell, leave);
        }
        Ok(())
    }
}

/// The core, the tray, the threads and the window, in the order that never leaves a daemon without
/// an owner. A failure names how the run leaves.
fn boot(handle: &AppHandle<Wry>, parts: &Parts) -> Result<(), Leave> {
    let shell = &parts.shell;
    let sink = Arc::clone(&parts.sink) as Arc<dyn EventSink>;
    let core = DesktopCore::start(parts.flags.options(), sink).map_err(|error| {
        // a start that failed after the log folder was settled (the daemon died in it) says so in
        // that folder too, beside the daemon's own standard error: "Details are in the logs"
        if let Some(dir) = error.log_dir() {
            inference_brain::desktop::shell_log::start(dir);
        }
        startup::outcome(&error, shell.language())
    })?;
    // From here the lines the shell says are in the log folder too, the lines said so far first.
    inference_brain::desktop::shell_log::start(&core.log_dir());
    shell.set_core(core);
    // A window beside the tray app has no icon of its own: the tray app is the icon, and a second
    // one would be the same daemon twice in the panel.
    if !shell.window_only() {
        build_tray(handle, shell)?;
    }
    shell.start_background();
    shell.present(&parts.flags);
    Ok(())
}

/// The shell's tray, built from the state the core is in. A tray that cannot be built ends the run
/// (`startup::tray_outcome`).
fn build_tray(handle: &AppHandle<Wry>, shell: &Arc<Shell>) -> Result<(), Leave> {
    let refused = |error: ShellError| startup::tray_outcome(&error, shell.language());
    let state = shell.tray_state().map_err(refused)?;
    let tray =
        tray::build(handle, &state, shell.language(), &on_tray_click(shell)).map_err(refused)?;
    shell.set_tray(Arc::new(tray));
    Ok(())
}

/// A run that does not go on: what this start began is stopped, the owner is told (a notification
/// and a dialog, and one line on standard error for a launcher's log), and the process leaves with
/// the status the outcome names once the dialog is dismissed. An outcome with no words leaves at once.
fn leave_with<R: Runtime>(handle: &AppHandle<R>, shell: &Shell, leave: Leave) {
    shell.abandon();
    let Some((title, body)) = leave.words else {
        handle.exit(leave.code);
        return;
    };
    say!("inference-brain: {title}: {body}");
    shell.notify(&title, &body);
    let code = leave.code;
    let leaving = handle.clone();
    handle
        .dialog()
        .message(body)
        .title(title)
        .kind(MessageDialogKind::Error)
        .show(move |_dismissed| leaving.exit(code));
}

/// One fact of the window, told to the shell's policy: a close hides, and a focus or a visibility
/// change sets the pace of the poller (AD-5).
fn on_window(
    door: Arc<WindowDoor<Wry>>,
) -> impl Fn(&tauri::Window<Wry>, &WindowEvent) + Send + Sync + 'static {
    move |window, event| {
        let label = window.label();
        match event {
            WindowEvent::CloseRequested { api, .. } => {
                window::close_requested(door.as_ref(), label, &|| api.prevent_close());
            }
            WindowEvent::Focused(focused) => {
                window::window_event(door.as_ref(), label, WindowFact::Focused(*focused));
            }
            WindowEvent::Destroyed => {
                window::window_event(door.as_ref(), label, WindowFact::Destroyed);
            }
            _ => {}
        }
    }
}

/// The click handler of the tray's menu and of the icon itself: an id. The clicks that answer at
/// once are carried out here, on the toolkit's main thread, and the rest are handed to the worker
/// thread ([`Shell::on_click`]). It returns at once, because the thread that heard the click is the
/// one that draws the window.
fn on_tray_click(shell: &Arc<Shell>) -> tray::Click<Wry> {
    let shell = Arc::downgrade(shell);
    Arc::new(move |_app, id| {
        if let Some(shell) = shell.upgrade() {
            shell.on_click(&id);
        }
    })
}

/// A request to exit: held while a stop of the daemon runs, so the daemon is gone before the
/// process is (AD-4), and held when it is the toolkit's own (it has no code: its last window is
/// gone), because the tray is the app and a closed window is no window.
fn leaving(app: &AppHandle, event: &RunEvent) {
    let RunEvent::ExitRequested { api, code, .. } = event else {
        return;
    };
    let Some(shell) = app.try_state::<Arc<Shell>>() else {
        return;
    };
    let cause = if code.is_none() {
        ExitCause::LastWindowGone
    } else {
        ExitCause::Asked
    };
    shell.exit_requested(cause, &|| api.prevent_exit());
}
