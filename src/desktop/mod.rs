//! The desktop shell's core in the library (layer L9): what the Tauri window needs, and nothing of
//! Tauri itself.
//!
//! `tray` is the tray as data — the state of the daemon, the menu the shell renders, and the action
//! each entry asks for; `open` is the two windows of the owner that the shell may open (a terminal
//! with the dashboard, the file manager on the logs) and the "Start at login" entry, which are
//! spawns and file writes and so live here, not in the shell.
//!
//! The window is a webview; it never touches the daemon. Everything it can ask sits behind
//! [`core::DesktopCore`], which owns the daemon through `app::daemon_child::DaemonChild` and the
//! per-user `app.lock` the tray app takes, opens the product service attached, runs one poller
//! thread over the terminal UI's dashboard contract (`poller`), keeps the token door (`token`) and
//! the UI preferences of `ui.toml` (`prefs`), and speaks to the shell in events (`events`) and one
//! typed error (`error`).
//!
//! The window may be gone while the core runs: the shell destroys the webview when it is closed
//! and builds one when it is shown. `route` keeps the page it closed on, and
//! [`core::DesktopCore::connection_known`] tells the new one where the connection stands.
//!
//! `usage` is the day of the Roles screen: the requests of every name the public port
//! routed and its routed switches, read from `GET /gateway/usage` and handed to the window
//! by the one command `role_usage`. The keys are the daemon's and the window's at
//! once; nothing of it is persisted, so a restart of the daemon starts the day again.
//!
//! One thing of `scan` is not the daemon's: it is the read-only look at what the machine already
//! holds — another program's models, runtimes and Hugging Face cache — for the setup wizard to
//! adopt in place. Its roots come from `platform::paths`, and it never writes.
//!
//! `energy` is the ledger of the background service as the window reads it: the energy of the CPU
//! package and the GPU board over any range, priced by the service's tariff
//! (`GET /energy/history`), handed to the window by the one command `energy_history`.
//! `energy_handover` is the one-time hand-over of an older price from `ui.toml` to that tariff.
//!
//! `suggestions` is the other read of the setup wizard and the Models screen: the tuning recipes of
//! this machine (the `recipes` directory below the product data root, validated by the loader) and
//! what one of them means on this machine's cards. Like the scan it writes nothing and never asks
//! the hub: a recipe's size is the recipe's own, or unknown.
//!
//! `crash` is the read of a crash bundle the Supervisor wrote: the last twenty lines of the
//! backend's standard error of one folder below the product's own log directory, for the window's
//! "why did it stop", and the open of that same folder in the desktop's file manager. It opens one
//! bounded file of one folder of this install, never a path of the window's choosing, writes
//! nothing and starts no process; [`core::DesktopCore::crash_summary`] and
//! [`core::DesktopCore::open_crash_folder`] are its two doors.
//!
//! Start at [`core::DesktopCore::start`]. The shell binary (`desktop/src-tauri`) is thin: a command
//! is a wrapper over a method here (style rule 13). That is why this module is a deliberate public
//! API, and why no crate-internal type crosses the boundary: `DashboardView` and
//! `telemetry_history` pass JSON through, which is the rule-9 exception registered in
//! `docs/development/style.md#exceptions`.
//!
//! `model_header` keeps the tensor-level read of a model file once per version of it (length and
//! modification time), for the page that prices every option of a row at every staged edit
//! (`preview_costs`, which also prices the options side by side on scoped threads).
//!
//! `timing` is the shell's own stopwatch, off unless `INFERENCE_BRAIN_TIMING=1`: the time of each
//! command, each event and each turn of the poller, and of the start, kept in memory and said to
//! `desktop.log` by the shell (`docs/development.md`, "Measuring the window").
//!
//! `preview` is the profile preview of a model row: the estimate, the state of every knob, the
//! effective command and the precedence ladder, worked out on a candidate catalog text. It takes
//! the catalog path and the machine figures as data ([`preview::PreviewSource`]), reads the file
//! and writes nothing; [`core::DesktopCore::profile_preview`] builds the source from the catalog
//! this core edits — the daemon's own — and from a machine it samples itself: the card, the host,
//! and the device memory of the model the daemon's status says is running, which the preview
//! counts as coming free.
//!
//! Invariants a reader must not break:
//!
//! - Nothing below L9 imports `desktop`; it is a front end's core and reaches down only.
//! - A preview writes nothing at all: no state file, no catalog, no mutation, no process. It reads
//!   the catalog, the metadata of a weights file, the card's memory (a GPU helper run) and one
//!   `GET /status`, for the process whose device memory a restart frees. A test answers the card
//!   from a synthetic probe and the status from the fake daemon, so no case runs a helper.
//! - A crash read opens one bounded file of one folder of this install: only a folder directly
//!   below `<log_dir>/crashes` of the log directory of `app.toml`, with both sides canonicalised,
//!   so a symbolic link planted in `crashes`, a path with a `..`, a sibling and the log directory
//!   itself are refused. A path of the window reaches no file manager, no daemon and no other file.
//! - The gateway token reaches no event, error, `Debug`, preference file, log line or store. Only
//!   `token_reveal` hands the value to a caller, and only [`token::RevealedToken`] holds it —
//!   redacted in every form, not serializable, zeroed on drop.
//! - Quit asks the daemon to shut down and waits up to the caller's deadline; at the deadline the
//!   model groups and a daemon this core owns are killed, and a daemon it only attached to is
//!   reported (AD-4). `force_quit` is the way out of a stop that never finishes, from another
//!   thread, also while a quit waits: a shell that must leave calls it, and never just exits. A core
//!   started to attach only (`DesktopOptions::attach_only`) asks the daemon for nothing on either:
//!   it never starts, stops or touches a daemon of the user's. [`core::DesktopCore::stop_kind`] is the
//!   fact the window's "Stopping" state tells a person from (`stop_saves`): a Quit that leaves the
//!   daemon alone shows no stop, and one that asks it to stop says a model's memory is saved first
//!   only when the dashboard shows a ready model whose launch keeps its prompt cache.
//! - The tray app and a window never both own the daemon, and a window never contends for it: a
//!   start that finds `app.lock` held **and a daemon that answers** is that owner's window
//!   ([`core::DesktopCore::window_only`], `start::Seat`). It takes no lock, attaches only (the
//!   `attach_only` rules hold: it starts, stops and touches no daemon), and the shell builds no tray
//!   icon for it and ends the process with the window. Its login entry stays the tray app's
//!   (`open::LoginTarget`). A held lock with no daemon behind it is `DesktopError::AlreadyRunning`.
//! - One poll is in flight at a time. The newest snapshot replaces an unread one in the core's
//!   mailbox; every answered poll is still one `emit`, so the sink coalesces for the window. A view
//!   is made once per poll and shared (an `Arc` in the mailbox and in the event): nothing copies
//!   the document, which is as big as the catalog, and `DashboardView::digest` lets the shell hold
//!   back a dashboard the window already has (`desktop/src-tauri/src/sent.rs`).
//! - The window's vocabulary for the product service is the allow-list of `dispatch`, and the
//!   daemon it starts again is `DesktopCore::start_daemon`, restarts is `DesktopCore::restart_daemon`
//!   (`ControlAction::RestartDaemon`, carried out by `DesktopCore::dispatch` itself): the shell
//!   owns the one daemon. A restart checks every precondition before it stops anything and a
//!   refusal leaves the daemon running: a missing catalog, work a stop would cut off
//!   (`restart_guard`: a GPU lease, a switch, a context probe, an open job) and a daemon this
//!   core did not start that does not run `app.toml`'s catalog (`catalog_link`).
//! - The product service makes no catalog on its own. A missing one is the snapshot's
//!   `catalog_state` and no daemon is started for it, nor for one that holds no model (the daemon
//!   cannot load either): a first run has neither, and the window's connection is `gone`, not
//!   `lost` (`poller`). The setup makes both: its first write (an engine installed or adopted,
//!   `dispatch::makes_catalog`) makes the starter catalog at the file of `app.toml` when no daemon
//!   is in the way (`catalog_link`, `Need::Setup`; with no `config` in `app.toml` that file is
//!   beside it, never in the working directory, and the write pins it into `app.toml`), and the
//!   catalog holding its first model starts the idle daemon by itself (`poller`, `idle_start`) and
//!   so does the start of a model with no daemon held (`core::first_run`); every other
//!   write is refused for a file that is not there. The catalog a rewrite lands in is the file the
//!   daemon on the socket names in `GET /status` **now**: `catalog_link` binds the service
//!   to it from every status the poller reads and at the door of every write, because the
//!   daemon's catalog is the one truth. A write is refused while that file is missing or
//!   not this user's, while a daemon that was not started here names no usable catalog (an older
//!   daemon, one without a catalog file, a relative path) or has gone, and when the daemon has
//!   moved off the file the window was showing; a queued write is pinned to the file its door saw.
//!   Roles are written to the user catalog the daemon names, and refused when it names none: the
//!   doors are in
//!   `DesktopCore::dispatch`.
//! - The polls carry `X-Inference-Brain-Client: gui-poll`, which the daemon keeps out of its
//!   request history beside `tui-poll` (`protocol::is_poll_tag`).
//!
//! The render policy of the webview is here too ([`webkit_dmabuf_workaround_needed`],
//! [`apply_webkit_render_environment`], and [`webkit_dmabuf_workaround_needed_in`] for a session
//! named as data): the shell asks for it on its main thread, before any thread starts, and the
//! `unsafe` that changes the environment stays in `platform`. It has two parts, and one trigger for
//! both: wherever the proprietary NVIDIA driver is loaded, in any session, the DMABUF renderer is
//! left alone (it paints a blank window there) and the compositor of the page is the CPU's, so the
//! window asks the model's card for nothing.

pub mod core;
pub mod crash;
pub mod credentials;
pub mod dashboard;
pub mod energy;
pub mod energy_price;
pub mod error;
pub mod events;
pub mod facts;
pub mod placement;
pub mod port_probe;
pub mod prefs;
pub mod preview;
pub mod preview_costs;
pub mod preview_edits;
pub mod preview_reach;
pub mod preview_reader;
pub mod raw_refusal;
pub mod restart_guard;
pub mod scan;
pub mod shell_log;
pub mod timing;
pub mod token;
pub mod tray;
pub mod usage;

pub(crate) mod catalog_link;
pub(crate) mod dispatch;
pub(crate) mod energy_handover;
pub(crate) mod exit;
pub(crate) mod idle_start;
pub(crate) mod login_watch;
pub(crate) mod manual_start;
pub(crate) mod model_header;
pub(crate) mod open;
pub(crate) mod pair_setup;
pub(crate) mod poller;
pub(crate) mod preview_fit;
pub(crate) mod product_link;
pub(crate) mod revive;
pub(crate) mod route;
pub(crate) mod side_by_side;
pub(crate) mod start;
pub(crate) mod stop_saves;
pub(crate) mod suggestions;
mod unadded;
mod untyped;

pub use crate::platform::render::{
    COMPOSITING_ENV, DMABUF_ENV, RenderDecision, RenderEnv, SAFE_RENDER_ENV, Setting,
};
pub use core::{DesktopCore, DesktopOptions};
pub use crash::CrashSummary;
pub use credentials::{CredentialEntry, CredentialsView, KeyringState};
pub use dashboard::{DashboardView, GatewayAuth, GatewayInfo};
pub use energy::{
    EnergyBucket, EnergyFigures, EnergyHistory, EnergyOwner, EnergyPrice, EnergyQuery,
    EnergySources, EnergyStep, EnergyTotals,
};
pub use error::{CatalogRefusal, DesktopError};
pub use events::{ConnectionState, DesktopEvent, EventSink, Listing, Notice, WindowState};
pub use port_probe::{LoopbackFamily, port_taken};
pub use prefs::{Contrast, Language, ModelsSort, ModelsView, Theme, UiMode, UiPrefs, UiSize};
pub use restart_guard::RestartBusy;
pub use scan::{FoundInstall, InstallKind};
pub use stop_saves::StopKind;
pub use token::{RevealedToken, SecretSink};
pub use tray::{TrayAction, TrayIcon, TrayItem, TrayLabel, TrayState};
pub use usage::{LastSwitch, RoleUsage, SwitchUsage};

/// The render policy for facts named as data: the rows of the module header of
/// `platform::render`, in one call. A shell that tests its startup hands this the table; the
/// process it runs in is answered by [`webkit_dmabuf_workaround_needed`].
pub fn webkit_dmabuf_workaround_needed_in(env: &RenderEnv) -> bool {
    crate::platform::render::needed_in(env)
}

/// Whether this process needs WebKitGTK to stop using the DMABUF renderer: a window with the
/// proprietary NVIDIA driver is blank without it, whatever the session. The shell asks on its main
/// thread, before it opens a window.
pub fn webkit_dmabuf_workaround_needed() -> bool {
    crate::platform::render::webkit_dmabuf_workaround_needed()
}

/// Installs the signal handlers of the process: `SIGTERM` and `SIGINT` set the flag a shell reads as
/// "the session is ending" ([`core::DesktopCore::shutdown_requested`]). A shell that owns a daemon
/// must stop it on that path, as it does for its own Quit, so the handler is the shell's first call
/// after the render policy.
pub fn install_shutdown_handlers() -> Result<(), DesktopError> {
    crate::platform::signals::install_shutdown_handlers().map_err(|source| DesktopError::Signals {
        source: DesktopError::cause(source),
    })
}

/// Applies the render policy and says what it decided: sets `WEBKIT_DISABLE_COMPOSITING_MODE=1`
/// when the proprietary NVIDIA driver is loaded (the card is the model's, and the window must not
/// ask it for memory), and `WEBKIT_DISABLE_DMABUF_RENDERER=1` for the same driver (the window is
/// blank without it), in every session type. A
/// variable the person already set is left as it is; [`RenderDecision::line`] is the one line a
/// shell logs.
///
/// # Errors
///
/// [`DesktopError::EnvironmentTooLate`] when the process already runs a second thread: the change
/// of an environment variable is only sound before the first one, so the call refuses and leaves
/// the environment as it was. Call it first thing in `main`, before the toolkit or the runtime
/// starts anything. The only `unsafe` in it lives in `platform`.
pub fn apply_webkit_render_environment() -> Result<RenderDecision, DesktopError> {
    use crate::platform::render::RenderError;
    crate::platform::render::apply_webkit_render_environment().map_err(
        |RenderError::NotSingleThreaded { threads }| DesktopError::EnvironmentTooLate { threads },
    )
}

#[cfg(all(test, unix))]
mod attach_quit_tests;
#[cfg(all(test, unix))]
mod autostart_dir_tests;
#[cfg(all(test, unix))]
mod autostart_tests;
#[cfg(all(test, unix))]
mod catalog_follow_tests;
#[cfg(test)]
mod catalog_link_tests;
#[cfg(all(test, unix))]
mod catalog_tests;
#[cfg(all(test, unix))]
mod core_tests;
#[cfg(test)]
mod crash_tests;
#[cfg(test)]
mod credentials_tests;
#[cfg(all(test, unix))]
mod daemon_fixture_tests;
#[cfg(all(test, unix))]
mod daemon_start_tests;
#[cfg(test)]
mod dashboard_listing_tests;
#[cfg(test)]
mod dashboard_share_tests;
#[cfg(test)]
mod dispatch_tests;
#[cfg(test)]
mod download_add_tests;
#[cfg(all(test, unix))]
mod energy_tests;
#[cfg(test)]
mod engine_previews_wire_tests;
#[cfg(test)]
mod error_tests;
#[cfg(test)]
mod events_tests;
#[cfg(test)]
mod expert_wire_tests;
#[cfg(test)]
mod facts_tests;
#[cfg(all(test, unix))]
mod first_run_tests;
#[cfg(test)]
mod fixture_contract_tests;
#[cfg(all(test, unix))]
mod folder_setup_door_tests;
#[cfg(all(test, unix))]
mod job_logs_tests;
#[cfg(all(test, unix))]
mod manual_start_core_tests;
#[cfg(test)]
mod model_header_tests;
#[cfg(test)]
mod model_serving_tests;
#[cfg(all(test, unix))]
mod pair_setup_tests;
#[cfg(test)]
mod pair_setup_wire_tests;
#[cfg(all(test, unix))]
mod parity_tests;
#[cfg(test)]
mod parity_wire_tests;
#[cfg(all(test, unix))]
mod poller_copy_tests;
#[cfg(test)]
mod poller_state_tests;
#[cfg(all(test, unix))]
mod poller_tests;
#[cfg(all(test, unix))]
mod poller_timing_tests;
#[cfg(test)]
mod prefs_tests;
#[cfg(test)]
mod preview_args_tests;
#[cfg(test)]
mod preview_auto_fit_tests;
#[cfg(test)]
mod preview_basalt_context_tests;
#[cfg(test)]
mod preview_cache_tests;
#[cfg(all(test, unix))]
mod preview_core_tests;
#[cfg(test)]
mod preview_costs_parses_tests;
#[cfg(test)]
mod preview_costs_tests;
#[cfg(test)]
mod preview_costs_threads_tests;
#[cfg(test)]
mod preview_edge0_tests;
#[cfg(test)]
mod preview_fit_tests;
#[cfg(test)]
mod preview_hybrid_tests;
#[cfg(test)]
mod preview_ram_reserve_tests;
#[cfg(test)]
mod preview_reach_preset_tests;
#[cfg(test)]
mod preview_reach_tests;
#[cfg(test)]
mod preview_reader_tests;
#[cfg(test)]
mod preview_strata_memory_tests;
#[cfg(test)]
mod preview_strata_tests;
#[cfg(test)]
mod preview_tests;
#[cfg(test)]
mod preview_unset_tests;
#[cfg(test)]
mod product_link_tests;
#[cfg(test)]
mod reach_wire_tests;
#[cfg(all(test, unix))]
mod restart_tests;
#[cfg(test)]
mod route_tests;
#[cfg(test)]
mod scan_tests;
#[cfg(all(test, unix))]
mod service_asks_core_tests;
#[cfg(test)]
mod setup_wire_tests;
#[cfg(test)]
mod shell_log_tests;
#[cfg(test)]
mod side_by_side_both_tests;
#[cfg(test)]
mod side_by_side_tests;
#[cfg(test)]
mod stop_saves_tests;
#[cfg(all(test, unix))]
mod stop_tests;
#[cfg(all(test, unix))]
mod suggestions_core_tests;
#[cfg(test)]
mod suggestions_tests;
#[cfg(test)]
mod telemetry_fixture_tests;
#[cfg(test)]
mod timing_tests;
#[cfg(all(test, unix))]
mod token_tests;
#[cfg(test)]
mod tray_tests;
#[cfg(test)]
mod unadded_tests;
#[cfg(test)]
mod untyped_tests;
#[cfg(all(test, unix))]
mod usage_tests;
#[cfg(test)]
mod warning_wire_tests;
#[cfg(all(test, unix))]
mod window_only_tests;
