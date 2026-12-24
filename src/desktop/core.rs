//! The core one desktop shell owns: the lock, the daemon, the product service, the poller, the
//! preferences, the token door and the way out.
//!
//! [`DesktopCore::start`] is the whole setup (`start` holds the order of it): read `app.toml`, take
//! the per-user `app.lock` the tray app takes (so the two cannot own a daemon at once; a start that
//! finds the lock held by the tray app and its daemon answering is that tray's window instead:
//! [`DesktopCore::window_only`]), read
//! `ui.toml`, open the product service on the daemon's catalog, attach to a daemon that answers on
//! the socket or start the idle one and own it (`app::daemon_child::DaemonChild`, AD-4), grant the
//! service the daemon's lifecycle controls, and start the one poller.
//!
//! The methods are what the Tauri commands wrap; a command that grows a branch moves here. Every
//! answer is typed, and the two reads that have no type of their own pass JSON through — the
//! exception registered in `docs/development/style.md#exceptions` (rule 9). Every method takes
//! `&self`: the shell shares the core between its threads, and a Force stop has to be possible
//! while a Quit holds the core on its own.
//!
//! Lock order, outermost first: `autostart_gate`, the gate of `idle` (`idle_start`), `daemon`, `window`, `connection`,
//! `prefs`, `app`, `poller`; the mailbox's slot is a leaf, held only to clone or replace the newest view, never
//! while another lock of the list is taken. No lock is held across a socket read, a keyring call, a file write or
//! the wait for an exit: `stop_daemon` takes the daemon out of its cell before it asks for a
//! shutdown, a change of the preferences writes `ui.toml` before it stores the values (`PrefsCell::change`, whose one turn at a time spans the write and is a serialization gate like `autostart_gate`, taken before the leaf that holds the values), and `set_autostart` copies
//! the config out of `app` (the `fn app` helper) and writes the entry and the file with the `app`
//! lock released. The one lock that spans a file write is `autostart_gate`, and it guards no data:
//! like the gate of `idle` it is a serialization gate, held for the whole of one "Start at login" toggle
//! so that two of them — the tray's and the window's — cannot interleave and leave the entry,
//! `app.toml` and the recorded value telling three things. The `app.lock` file is released when the
//! core drops.
//!
//! The catalog the window edits is the one the daemon on the socket names **now**
//! (`configuration.catalog_path` of `GET /status`; the daemon's catalog is the one truth). `catalog_link` settles it into the product service's binding from every status the
//! poller reads, and a product action that rewrites the catalog (or the user catalog, for a role)
//! goes through its door first (`catalog_door`): a fresh look at the daemon, the typed refusals of
//! a daemon that names nothing usable, of a file that is not there or not this user's, and of a
//! write made for a file the daemon has moved off — and the job is pinned to the binding the door
//! saw, so it is refused, not written, if the daemon moves again before it writes. The file of
//! `app.toml` ([`AppConfig::catalog_path`]) is the catalog only when no daemon answers, and when a
//! daemon this core started names none: that daemon was started with it.
//!
//! "Start at login" is one setting, `app.toml`'s `autostart`, which the tray, the window and a
//! `--autostart` launch all read. The window's `SetAutostart` action is therefore not queued on the
//! product service (its own writer keeps a second copy of the toggle that no launch reads):
//! `dispatch` carries it out through [`DesktopCore::set_autostart`], the call the tray makes, and
//! answers with a job that is done when it is made. Every product snapshot the core hands out or
//! publishes shows that value. A core that owns its daemon first makes sure the entry exists when
//! the setting is on (`open::startup_setting`), and shows the setting as off when the entry cannot be
//! written, so that "Start at login" is never shown on with nothing behind it.
//!
//! Quit is the tray's semantics: ask the daemon to shut down, wait up to the caller's deadline for
//! its exit, and at the deadline kill the model groups and a daemon we own; a daemon we do not own
//! is reported, not signalled. [`DesktopCore::force_quit`] is the way out of a stop that never
//! finishes, from any thread, also while a quit is waiting: it brings that wait's deadline to
//! now, and returns when the kill is done. A shell that has to leave while a quit is running calls
//! it first; that is the one way out that cannot orphan the daemon. A core that was started to
//! attach only (`attach_only`, the smoke and the gate) leaves the daemon alone: its Quit and its
//! Force stop stop the poller and ask the daemon for nothing, because `--attach-only` is documented
//! as never starting, stopping or touching a daemon of the user's.
//!
//! The window may be gone while the core runs (the shell destroys the webview when it is closed):
//! the core keeps the page it closed on ([`DesktopCore::route`]) and tells a window that is built
//! again where the connection stands ([`DesktopCore::connection_known`]).

use super::catalog_link::{CatalogLink, Need};
use super::crash::{self, CrashSummary};
use super::credentials::{self, CredentialsView};
use super::dashboard::{DashboardView, GatewayInfo, GatewayReply, ServingState};
use super::dispatch;
use super::error::DesktopError;
use super::events::{ConnectionState, DesktopEvent, EventSink, Notice, WindowState};
use super::exit::{Exit, Stopping};
use super::facts::{self, ProfileFacts};
use super::idle_start::IdleStart;
use super::login_watch::LoginWatch;
use super::open::{self, LoginTarget};
use super::pair_setup;
use super::poller::{Link, Mailbox, Paces, Poller, PollerOptions, WindowCell};
use super::prefs::{PrefsCell, UiPrefs};
use super::preview::{self, KnobEdit, MachineMemory, PreviewSource, ProfilePreview};
use super::preview_costs::{self as costs, CostCandidate, CostPreview};
use super::preview_edits::StagedEdits;
use super::preview_reader::StagedReader;
use super::product_link;
use super::restart_guard;
use super::route::RouteMemory;
use super::start::{self, ATTACH_BUDGET, Prepared, Tuning};
use super::stop_saves::{self, StopKind};
use super::suggestions;
use super::timing::{self, StartTimes};
use super::token::{self, RevealedToken, SecretSink};
use super::tray::{self, TrayState};
use super::usage::RoleUsage;
use crate::app::client::MUTATION_TIMEOUT;
use crate::app::config::AppConfig;
use crate::app::daemon_child::{DaemonChild, QUIT_TIMEOUT};
use crate::backends::builds::ProbeHold;
use crate::product::recipes::tuning::{AutoFit, RecipeView};
use crate::product::{
    AppUpdate, AutostartIssue, CatalogBinding, ControlAction, EngineFacts, FolderSetupRequest,
    JobId, JobSnapshot, JobStatus, ModelDraft, PairSetupRequest, ProductAction, ProductError,
    ProductService, ProductSnapshot, models_dir_of,
};
use crate::protocol::GUI_POLL_TAG;
use crate::protocol::client::{ControlClient, READ_TIMEOUT};
use crate::protocol::dashboard::dashboard_path;
use crate::sync::LockExt;
use serde_json::Value;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod first_run;

/// How long a Force stop waits for a quit that is under way to finish its kill: the shutdown
/// request is bound to five seconds, and the kill itself is immediate.
const FORCE_WAIT: Duration = Duration::from_secs(15);
/// How long a call that asked for a check of the release feeds waits for it to end: a check is
/// bounded per request (20 s each), and the person who asked for one sees what it found.
const RELEASE_CHECK_WAIT: Duration = Duration::from_secs(60);

/// Tells the window what the start found out before it had a window to tell: the notices of the
/// preferences file.
fn announce(sink: &dyn EventSink, notices: Vec<Notice>) {
    for notice in notices {
        sink.emit(DesktopEvent::Notice(notice));
    }
}

/// What the shell hands the core before it starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DesktopOptions {
    /// `app.toml`. The default is the app's own config file of this session.
    pub app_config: Option<PathBuf>,
    /// The program started as the idle daemon: `ib`. The default is `INFERENCE_BRAIN_CONTROL_BIN`,
    /// the `ib` beside the running executable, or `ib` for the path to find.
    pub control_binary: Option<PathBuf>,
    /// Never start a daemon: attach to one that answers, and say so when none does. The smoke test
    /// and the gate run the shell this way.
    pub attach_only: bool,
    /// The process was started by the session, not by a person: obey the "Start at login" toggle.
    pub autostart_launch: bool,
    /// The directory of the per-user `app.lock`. The default is the app's state directory of this
    /// session; a run that names its own (a portable install, a test of another crate, which the
    /// library refuses the person's real one) takes the lock there.
    pub state_dir: Option<PathBuf>,
    /// The root of the product's files: runtimes, models, staging, job logs and product state. The
    /// default is the per-user data directory.
    pub data_root: Option<PathBuf>,
    /// The directory of the "Start at login" entry. The default is the session's XDG autostart
    /// directory, which a test of another crate is refused and names its own instead.
    pub autostart_dir: Option<PathBuf>,
}

/// The shell's one owner of the daemon, the poller, the product service and the preferences.
///
/// One per process: the `app.lock` it holds is the lock the tray app takes, so a second window and
/// `ib app` cannot own a daemon at once. The methods are the vocabulary of the Tauri commands;
/// they take `&self`, because the shell shares the core between its threads.
pub struct DesktopCore {
    /// Where the daemon answers: the socket of the app config of this run.
    socket: PathBuf,
    /// `app.toml` as read, for the daemon this core starts again. A `Mutex` because the
    /// "Start at login" toggle writes the file and records the new value: the copy is read on the
    /// command's thread, the write is made outside the lock, and the result is put back.
    app: Arc<Mutex<AppConfig>>,
    /// One "Start at login" toggle at a time. The toggle is a copy of `app.toml`, the write of the
    /// entry, the write of the file and the recorded value, and the tray's click worker and the
    /// window's blocking pool reach the call from two threads: two of them at once can leave the
    /// entry, the file and the value telling three different things. The gate spans the whole of
    /// one toggle, as `start_gate` spans the whole of one start; it guards no data of its own.
    autostart_gate: Mutex<()>,
    /// The `app.toml` of this run, as it was named: the file the toggle writes.
    app_config: PathBuf,
    /// What the "Start at login" entry names: this executable with `--autostart`, or the tray app
    /// when this core is only its window.
    login: LoginTarget,
    /// The directory the "Start at login" entry is written to.
    autostart_dir: PathBuf,
    /// What "Start at login" is: `app.toml`'s `autostart`, the one setting the tray, the window and a
    /// `--autostart` launch all read, and the entry that makes it true, looked at again every time
    /// it is asked (`login_watch`). The poller shows it in every product snapshot.
    autostart: Arc<LoginWatch>,
    /// The program started as the daemon.
    control: PathBuf,
    /// Never start a daemon.
    attach_only: bool,
    /// The lock file of the run. Held for the life of the core; dropping it releases the lock.
    /// `None` for the window of the tray app's daemon, which holds the lock.
    _lock: Option<File>,
    /// The daemon: `Some` while it is ours to stop, `None` once a quit took it out or the one we
    /// owned has exited.
    daemon: Arc<Mutex<Option<DaemonChild>>>,
    /// The start of the idle daemon, with its gate (one start at a time: a second caller waits and
    /// then finds the first one's), which the poller uses too for the first model of a first run.
    idle: Arc<IdleStart>,
    /// What a quit and a force stop share.
    exit: Arc<Exit>,
    /// The product service, opened attached: a mutation is its job, never a supervisor of its own.
    service: ProductService,
    /// Which catalog the service is bound to: settled from every status the poller reads, from the
    /// start, and at the door of every write.
    link: Arc<CatalogLink>,
    /// A client of the socket tagged as a front end's own read, like the polls: the views pull
    /// these on a timer, and they do not belong in the request history of a person's requests.
    client: ControlClient,
    prefs_path: PathBuf,
    prefs: Arc<PrefsCell>,
    /// The page the window closed on: a window built again opens there.
    route: RouteMemory,
    window: Arc<Mutex<WindowCell>>,
    mailbox: Arc<Mailbox>,
    connection: Arc<Mutex<Link>>,
    sink: Arc<dyn EventSink>,
    poller: Mutex<Option<Poller>>,
}

/// What the window knows, from its connection and its newest dashboard, about a model that serves:
/// one rule answers the window's version probe and the product service's device check. It holds
/// while the connection has not settled, answers "no model" once the connection is announced gone
/// and no view ever arrived, and otherwise says what the newest view says.
fn serving_state_of(mailbox: &Mailbox, connection: &Mutex<Link>) -> ServingState {
    // The guard of `connection` ends with this statement, so the arms never hold it while they
    // lock the mailbox's slot.
    let announced = connection.lock_recover().announced_state();
    match announced {
        None => ServingState::Unknown,
        Some(ConnectionState::Gone) if mailbox.latest().is_none() => ServingState::NotServing,
        _ => ServingState::from_view(mailbox.latest().as_deref()),
    }
}

/// The service starts a program of an installed build beside the model only when the newest
/// dashboard says none serves (the device check after an install, `product::device_check`): the
/// same rule as the window's version probe, so one question gets one answer.
fn tell_the_service_when_a_model_serves(
    service: &ProductService,
    mailbox: &Arc<Mailbox>,
    connection: &Arc<Mutex<Link>>,
) {
    let mailbox = Arc::clone(mailbox);
    let connection = Arc::clone(connection);
    service.set_model_serving(move || serving_state_of(&mailbox, &connection).holds_probe());
}

/// A refusal of the product service, in its own words.
fn product_error(source: ProductError) -> DesktopError {
    DesktopError::Product {
        source: DesktopError::cause(source),
    }
}

impl DesktopCore {
    /// Sets up one shell: the config, the lock, the preferences, the product service, the daemon
    /// and the poller. Every failure is a [`DesktopError`] with the words a window shows, and a
    /// failure never leaves a daemon this call started behind.
    pub fn start(options: DesktopOptions, sink: Arc<dyn EventSink>) -> Result<Self, DesktopError> {
        let tuning = Tuning {
            state_dir: options.state_dir.clone(),
            data_root: options.data_root.clone(),
            autostart_dir: options.autostart_dir.clone(),
            ..Tuning::default()
        };
        Self::start_with(options, &tuning, sink)
    }

    /// [`DesktopCore::start`] with the knobs a test turns.
    pub(crate) fn start_with(
        options: DesktopOptions,
        tuning: &Tuning,
        sink: Arc<dyn EventSink>,
    ) -> Result<Self, DesktopError> {
        let began = Instant::now();
        let mut prepared = start::prepare(options, tuning)?;
        let mut times = StartTimes {
            prepare: began.elapsed(),
            service_open: prepared.service_open,
            ..StartTimes::default()
        };
        // from here a failure stops the daemon this call started, before the lock is released
        let lap = Instant::now();
        let spawned = start::open_daemon(&prepared)?;
        times.daemon = lap.elapsed();
        if spawned.holds_a_daemon() {
            let lap = Instant::now();
            let attach = product_link::attach(&prepared.service)?;
            // a service that has not attached in its bound is not a failed start: the attach job
            // answers as a product event, and the poller attaches again once the daemon answers
            product_link::wait_settled(&prepared.service, &attach, ATTACH_BUDGET);
            times.attach = lap.elapsed();
        }
        announce(sink.as_ref(), std::mem::take(&mut prepared.notices));
        let core = Self::assemble(prepared, spawned.release(), tuning.paces, sink);
        tell_the_service_when_a_model_serves(&core.service, &core.mailbox, &core.connection);
        // the window's first snapshot must speak of the catalog the daemon on the socket runs, not
        // of the file this process happens to have in its `app.toml`; nothing was shown before,
        // so a move to the daemon's file is not a refusal of anything
        let lap = Instant::now();
        core.link.look(&core.client);
        times.look = lap.elapsed();
        timing::keep_start(times);
        Ok(core)
    }

    /// The cells the poller shares with the shell, and the thread that reads the dashboard: built
    /// once, because a daemon, a window and a mailbox that change hands mid-start is the kind of
    /// half-owned state this module exists to avoid.
    fn assemble(
        prepared: Prepared,
        daemon: Option<DaemonChild>,
        paces: Paces,
        sink: Arc<dyn EventSink>,
    ) -> Self {
        let (autostart, prefs, handover) = prepared.start_shared();
        let Prepared {
            app,
            app_config,
            login,
            autostart_dir,
            control,
            attach_only,
            prefs_path,
            service,
            guard,
            ..
        } = prepared;
        let socket = app.socket.clone();
        let daemon = Arc::new(Mutex::new(daemon));
        let link = Arc::new(CatalogLink::of(&service, &app, &daemon));
        let idle = IdleStart::shared(app, &control, &daemon, prepared.idle);
        let window = Arc::new(Mutex::new(WindowCell::default()));
        let mailbox = Arc::new(Mailbox::default());
        let connection = Arc::new(Mutex::new(Link::default()));
        let poller = Poller::start(PollerOptions {
            socket: socket.clone(),
            sink: Arc::clone(&sink),
            paces,
            daemon: Arc::clone(&daemon),
            window: Arc::clone(&window),
            mailbox: Arc::clone(&mailbox),
            connection: Arc::clone(&connection),
            service: Some(service.clone()),
            catalog: Some(Arc::clone(&link)),
            autostart: Some(Arc::clone(&autostart)),
            idle: (!attach_only).then(|| Arc::clone(&idle)),
            handover: Some(handover),
        });
        Self {
            client: ControlClient::new(&socket).with_client_tag(GUI_POLL_TAG),
            socket,
            control,
            attach_only,
            _lock: guard,
            daemon,
            exit: idle.exit(),
            app: idle.app(),
            idle,
            service,
            link,
            autostart_gate: Mutex::new(()),
            app_config,
            login,
            autostart_dir,
            autostart,
            prefs_path,
            prefs,
            route: RouteMemory::default(),
            window,
            mailbox,
            connection,
            sink,
            poller: Mutex::new(Some(poller)),
        }
    }

    /// The newest dashboard the poller published. Before the first poll answers, one read is made
    /// here, so the shell's first command has data or the reason there is none.
    pub fn dashboard(&self) -> Result<Arc<DashboardView>, DesktopError> {
        if let Some(view) = self.mailbox.latest() {
            return Ok(view);
        }
        let body = self.read_text(&dashboard_path(None))?;
        let view = Arc::new(DashboardView::from_body(&body)?);
        self.mailbox.publish(Arc::clone(&view));
        Ok(view)
    }

    /// The product service this core runs, for a test that asks it what the core told it.
    #[cfg(all(test, unix))]
    pub(crate) fn service(&self) -> &ProductService {
        &self.service
    }

    /// What the window knows about a model that serves, from its connection and its newest
    /// dashboard: the one rule the version probe and the product service's device check share. It
    /// reads no daemon and waits for nothing, so it can be asked right before a program is started.
    pub(crate) fn serving_state(&self) -> ServingState {
        serving_state_of(&self.mailbox, &self.connection)
    }

    /// The window's answer to the version probe, asked right before each program: run it, or hold
    /// it back and say why (a model serves, or the background service has not settled).
    pub fn probe_hold(&self) -> ProbeHold {
        match self.serving_state() {
            ServingState::Serving => ProbeHold::Model,
            ServingState::NotServing => ProbeHold::Run,
            ServingState::Unknown => ProbeHold::Waiting,
        }
    }

    /// Whether the window's version probe is held back: the probe runs only when the connection is
    /// settled and no model serves — while the connection has not settled, or the newest dashboard
    /// has not affirmatively said a model does not run, it is held.
    pub fn holds_version_probe(&self) -> bool {
        self.serving_state().holds_probe()
    }

    /// The hour of per-second telemetry, as the daemon keeps it: the chart's JSON, passed through
    /// to the schema that reads it (rule 9, the registered exception).
    pub fn telemetry_history(&self) -> Result<Value, DesktopError> {
        const HISTORY: &str = "/telemetry/history";
        let body = self.read_text(HISTORY)?;
        serde_json::from_str(&body).map_err(|source| DesktopError::Control {
            path: HISTORY.to_owned(),
            source: DesktopError::cause(source),
        })
    }

    /// The launch's finished requests past the last few, as the daemon keeps them: the same
    /// pass-through as the hour of samples (rule 9, the registered exception), read by the speed
    /// card of a range over more than the last few requests.
    pub fn telemetry_requests(&self) -> Result<Value, DesktopError> {
        const REQUESTS: &str = "/telemetry/requests";
        let body = self.read_text(REQUESTS)?;
        serde_json::from_str(&body).map_err(|source| DesktopError::Control {
            path: REQUESTS.to_owned(),
            source: DesktopError::cause(source),
        })
    }

    /// The public inference port: where it stands and how it guards itself. Never the token: it is
    /// not in that read, and the token door is `token_*`.
    pub fn gateway(&self) -> Result<GatewayInfo, DesktopError> {
        const GATEWAY: &str = "/gateway";
        let body = self.read_text(GATEWAY)?;
        let reply: GatewayReply =
            serde_json::from_str(&body).map_err(|source| DesktopError::Control {
                path: GATEWAY.to_owned(),
                source: DesktopError::cause(source),
            })?;
        Ok(reply.into())
    }

    /// The day of the public inference port: the requests of each name it routed, and its routed
    /// switches — how many landed, the last one, how many a rule refused. `GET /gateway/usage`,
    /// read on demand for the Roles screen; the window asks it every ten seconds while the
    /// screen is shown, and the figures live in the daemon's memory only, so a restart of the
    /// daemon starts the day again. A daemon of a build without the read answers the command with
    /// its own words for a route it does not speak.
    pub fn role_usage(&self) -> Result<RoleUsage, DesktopError> {
        const USAGE: &str = "/gateway/usage";
        let body = self.read_text(USAGE)?;
        serde_json::from_str(&body).map_err(|source| DesktopError::Control {
            path: USAGE.to_owned(),
            source: DesktopError::cause(source),
        })
    }

    /// One product action, as a job: the identifier the product events report it under. Only the
    /// actions [`dispatch::allow`] lets a window send are queued; the rest are refused with a
    /// typed error and queue nothing.
    pub fn dispatch(&self, action: ProductAction) -> Result<JobId, DesktopError> {
        dispatch::allow(&action)?;
        if let ProductAction::SetAutostart { enabled } = action {
            return self.set_autostart_as_job(enabled);
        }
        if matches!(
            action,
            ProductAction::Control {
                command: ControlAction::RestartDaemon
            }
        ) {
            return self.restart_daemon_as_job();
        }
        if dispatch::needs_daemon(&action) {
            self.ensure_daemon()?;
        }
        let pin = self.catalog_door(&action)?;
        if dispatch::makes_catalog(&action) {
            self.pin_catalog()?;
        }
        let queued = match pin {
            Some(pin) => self.service.dispatch_pinned(action, pin),
            None => self.service.dispatch(action),
        };
        let id = queued.map_err(|source| DesktopError::Product {
            source: DesktopError::cause(source),
        })?;
        self.poll_now();
        Ok(id)
    }

    /// The window's "Start at login" is the tray's: one setting, `app.toml`'s, written together
    /// with the entry by [`DesktopCore::set_autostart`]. The product service's own writer is not
    /// used, because it would keep a second copy of the toggle that a `--autostart` launch never
    /// reads. The answer is a finished job, so the window follows an id as it does for any action.
    fn set_autostart_as_job(&self, enabled: bool) -> Result<JobId, DesktopError> {
        self.set_autostart(enabled)?;
        self.poll_now();
        let message = if enabled {
            "Autostart enabled for this user"
        } else {
            "Autostart disabled for this user"
        };
        Ok(self.service.finished_job(
            &ProductAction::SetAutostart { enabled },
            serde_json::json!({ "enabled": enabled }),
            message,
        ))
    }

    /// The window's "Restart now" (after a new gateway key): the shell owns the daemon, so it stops
    /// it and starts it again itself ([`DesktopCore::restart_daemon`]) and answers with a finished
    /// job, as it does for the "Start at login" toggle.
    fn restart_daemon_as_job(&self) -> Result<JobId, DesktopError> {
        self.restart_daemon()?;
        Ok(self.service.finished_job(
            &ProductAction::Control {
                command: ControlAction::RestartDaemon,
            },
            serde_json::json!({ "restarted": true }),
            "The daemon was restarted",
        ))
    }

    /// The doors an action that writes a catalog passes before it is queued: a fresh look at the
    /// daemon, so that the file the write lands in is the catalog it names now (`catalog_link`
    /// holds the refusals), and the binding the job is pinned to. An action that writes no catalog
    /// passes with none.
    fn catalog_door(&self, action: &ProductAction) -> Result<Option<CatalogBinding>, DesktopError> {
        let need = if dispatch::makes_catalog(action) {
            Need::Setup
        } else if dispatch::writes_catalog(action) {
            Need::Catalog
        } else if dispatch::writes_user_catalog(action) {
            Need::Roles
        } else {
            return Ok(None);
        };
        self.link.door(&self.client, need).map(Some)
    }

    /// The recommended setup of a model and an engine pair: installs the engine, downloads the
    /// model and starts it, as one job whose progress the window follows. One at a time; see
    /// `pair_setup` for the doors it passes.
    pub fn set_up_pair(
        self: &Arc<Self>,
        request: &PairSetupRequest,
    ) -> Result<JobId, DesktopError> {
        pair_setup::start(self, &self.service, request)
    }

    /// The setup of a model folder the Hugging Face tab listed: the folder is checked and
    /// downloaded whole, the engine is installed when it is missing, the row is added and the
    /// model started, as one job whose progress the window follows. One at a time, with the pair
    /// setup; see `pair_setup`.
    pub fn set_up_model_folder(
        self: &Arc<Self>,
        request: &FolderSetupRequest,
    ) -> Result<JobId, DesktopError> {
        pair_setup::start_folder(self, &self.service, request)
    }

    /// A model file the setup found in the models folder, registered as a row that replaces none, behind the
    /// doors of a window's `RegisterModel` (`pair_setup`). The key is numbered inside the write.
    pub(crate) fn register_found_model(&self, draft: &ModelDraft) -> Result<String, DesktopError> {
        let action = ProductAction::RegisterModel {
            draft: draft.clone(),
        };
        dispatch::allow(&action)?;
        let refused = DesktopError::Refused {
            action: "register_model",
            reason: "no catalog to write to",
        };
        let pin = self.catalog_door(&action)?.ok_or(refused)?;
        let key = self.service.register_found_model(&pin, draft);
        self.poll_now();
        key.map_err(|source| DesktopError::Product {
            source: DesktopError::cause(source),
        })
    }

    /// Asks a running job to stop. The worker notices at its next bound; a job that has finished
    /// answers with a refusal, not with silence.
    pub fn cancel_job(&self, id: &str) -> Result<(), DesktopError> {
        self.service
            .cancel_job(id)
            .map_err(|source| DesktopError::Product {
                source: DesktopError::cause(source),
            })?;
        self.poll_now();
        Ok(())
    }

    /// The one-button setup that is under way, when one is: its downloads and checks run in this
    /// process, so a Quit ends it, and the tray's Quit asks in the window first.
    pub fn setup_underway(&self) -> Option<JobSnapshot> {
        self.service.snapshot().jobs.into_iter().find(|job| {
            job.setup.is_some() && matches!(job.status, JobStatus::Queued | JobStatus::Running)
        })
    }

    /// The product service's state now: its jobs, the catalog, and who owns its supervisor.
    pub fn product_snapshot(&self) -> ProductSnapshot {
        let mut snapshot = self.service.ranked_snapshot();
        self.autostart.apply(&mut snapshot);
        snapshot
    }

    /// The profile preview of the row `model_key` in the catalog this core edits — the file the
    /// daemon on the socket names, and the file of `app.toml` when none does (the same truth the
    /// catalog door uses) — with the knob `edits` the window is staging: the estimate in its parts,
    /// the state of every knob, the effective command and the precedence ladder.
    ///
    /// `args` are the raw arguments the person is still typing, as tokens: the answer is then the
    /// same document over the row with those `args` in place of the saved ones (nothing is
    /// saved), so the live command preview and the conflict list are the library's. `None` is the
    /// row as it is saved.
    ///
    /// It reads the catalog, the metadata of the weights file, the card's memory (a helper run, so
    /// it holds no lock while it waits) and the daemon's status for the model that runs now — its
    /// device memory is what a restart of the row's launch gives back, so the preview counts it as
    /// coming free. It writes nothing: no catalog, no state file, no mutation. A catalog that is
    /// not there is a [`preview::PreviewError::Catalog`], never a file created.
    ///
    /// # Errors
    ///
    /// [`DesktopError::Preview`] with the preview's own words.
    pub fn profile_preview(
        &self,
        model_key: &str,
        edits: &[KnobEdit],
        args: Option<&[String]>,
    ) -> Result<ProfilePreview, DesktopError> {
        self.profile_preview_over(self.sample_machine(), model_key, edits, args)
    }

    /// [`DesktopCore::profile_preview`] with the picture reader the window has staged: the estimate
    /// and the fit count its bytes (on) or none (off) for the projector, as the model page shows
    /// the switch before it is applied (`preview_reader`), and with the fields that leave the row
    /// beside the fields to set (`preview_edits::StagedEdits`): the Memory slider takes the rope
    /// fields out of the row when it goes back below a model's trained length.
    ///
    /// # Errors
    ///
    /// [`DesktopError::Preview`] with the preview's own words.
    pub fn profile_preview_staged(
        &self,
        model_key: &str,
        edits: &StagedEdits,
        args: Option<&[String]>,
        reader: Option<StagedReader>,
    ) -> Result<ProfilePreview, DesktopError> {
        let source = PreviewSource::new(self.service.catalog_path(), self.sample_machine());
        Ok(preview::profile_preview_edited(
            &source, model_key, edits, args, reader,
        )?)
    }

    /// The machine a preview of this run judges against: the card of the daemon's newest
    /// dashboard with the memory the daemon attributed to the model it runs, which a restart of the
    /// row's launch gives back. The window cannot attribute it itself: on Windows the model's
    /// processes are the daemon's Job object.
    fn sample_machine(&self) -> MachineMemory {
        // best effort: a daemon that answers nothing leaves the card unknown, and the preview of a
        // row of the catalog still works.
        let board = self
            .dashboard()
            .map(|view| view.gpu_memory())
            .unwrap_or_default();
        MachineMemory::sample(&board)
    }

    /// [`DesktopCore::profile_preview`] on a machine named as data: what a test hands in instead of
    /// a card.
    #[cfg(all(test, unix))]
    pub(crate) fn profile_preview_on(
        &self,
        machine: MachineMemory,
        model_key: &str,
        edits: &[KnobEdit],
    ) -> Result<ProfilePreview, DesktopError> {
        self.profile_preview_over(machine, model_key, edits, None)
    }

    /// [`DesktopCore::profile_preview_on`] over raw arguments being typed.
    pub(crate) fn profile_preview_over(
        &self,
        machine: MachineMemory,
        model_key: &str,
        edits: &[KnobEdit],
        args: Option<&[String]>,
    ) -> Result<ProfilePreview, DesktopError> {
        let source = PreviewSource::new(self.service.catalog_path(), machine);
        Ok(preview::profile_preview_over(
            &source, model_key, edits, args,
        )?)
    }

    /// The memory price of every option of one row, in **one** read: each candidate launch the
    /// window draws an option of (a preset, a placement, a cache precision, a look-ahead depth),
    /// answered with the estimate, the verdict and the weight split of that launch. The catalog is
    /// read once and the model file once, whatever the number of candidates; nothing is written, no
    /// process starts and no daemon is asked, so it answers with the daemon gone. See
    /// [`preview_costs`].
    ///
    /// # Errors
    ///
    /// [`DesktopError::Preview`] with the preview's own words, including the refusal of a list over
    /// [`preview_costs::MAX_COST_CANDIDATES`].
    pub fn profile_costs(
        &self,
        model_key: &str,
        candidates: &[CostCandidate],
    ) -> Result<CostPreview, DesktopError> {
        let source = PreviewSource::new(self.service.catalog_path(), self.sample_machine());
        Ok(costs::profile_costs(&source, model_key, candidates)?)
    }

    /// The facts behind the options of the Expert view for the row `model_key` of the catalog this
    /// core edits: which choice of each setting the engine, its build and the model can take, and
    /// what the model's file and this PC say (layers, an MTP head, the projector, the sampling sets,
    /// draft models). See [`facts`]. It reads the catalog, the metadata of the weights and the
    /// files of the engine's installation, writes nothing and starts no process, so it answers with
    /// the daemon gone.
    ///
    /// # Errors
    ///
    /// [`DesktopError::Preview`] with the library's own words.
    pub fn profile_facts(&self, model_key: &str) -> Result<ProfileFacts, DesktopError> {
        Ok(facts::profile_facts(
            &self.service.catalog_path(),
            model_key,
        )?)
    }

    /// The tuning recipes of this machine, as the window renders them: the `recipes` directory
    /// below the product data root, every file validated, in file-name order. Nothing is written
    /// and no daemon is asked; see [`suggestions`].
    ///
    /// # Errors
    ///
    /// [`DesktopError::Recipes`] with the loader's words, which name the file and the field.
    pub fn recipes_list(&self) -> Result<Vec<RecipeView>, DesktopError> {
        suggestions::list(&self.service.snapshot().paths.root)
    }

    /// What the recipe `id` means on this machine's cards: its auto-fit against the hardware the
    /// product service inventoried.
    ///
    /// # Errors
    ///
    /// [`DesktopError::UnknownRecipe`] for an id that no recipe has, [`DesktopError::Recipes`]
    /// when the directory cannot be read.
    pub fn recipes_fit(&self, id: &str) -> Result<AutoFit, DesktopError> {
        let snapshot = self.service.snapshot();
        suggestions::fit(&snapshot.paths.root, id, &snapshot.hardware)
    }

    /// The credentials the product uses — the Hugging Face token and the names the catalog's models
    /// refer to — and whether the operating-system store holds each, by name and never by value
    /// ([`credentials`]). It asks the store, which may wait for its owner to unlock it, so it runs
    /// on the caller's thread with no lock held; a store that does not answer is the view's
    /// [`credentials::KeyringState::Unavailable`], not an error.
    pub fn credentials(&self) -> CredentialsView {
        let models = self.service.snapshot().catalog.models;
        credentials::view(&credentials::known_names(&models))
    }

    /// The facts of the Engines screen: how far each registered build is known, whether its program
    /// is there, the version this release has tried for each engine, the guided setup, and the
    /// opt-in for offers (`product::engine_facts`). Regular files are read (4 GiB at most each); on
    /// Windows `wsl.exe` is run once to list the distributions. No engine, model or daemon is
    /// started, no daemon is asked, and the facts are made from the files that are there. This read
    /// asks GitHub nothing and starts no check: it answers from the documents the last check wrote
    /// and says when that was, whether a check runs and what the last one refused with (`feed`). A
    /// check is asked for by [`DesktopCore::check_engine_releases`].
    ///
    /// # Errors
    ///
    /// [`DesktopError::Product`] when the state file cannot be read.
    pub fn engine_facts(&self) -> Result<EngineFacts, DesktopError> {
        // `configuration_error` is for the shell's log, which says it once: the library does not log.
        self.service
            .engine_facts()
            .map_err(|source| DesktopError::Product {
                source: DesktopError::cause(source),
            })
    }

    /// Turns the offers of newer, untested versions on or off. Off is the default.
    ///
    /// # Errors
    ///
    /// [`DesktopError::Product`] when the state file cannot be written.
    pub fn set_engine_offers(&self, enabled: bool) -> Result<(), DesktopError> {
        self.service
            .set_engine_offers(enabled)
            .map_err(|source| DesktopError::Product {
                source: DesktopError::cause(source),
            })
    }

    /// Asks for a check of the release feeds now, waits for it to end and answers with the facts
    /// as that check left them — the newest upstream release of every engine the feeds cover.
    ///
    /// The check is one background thread of the product service; requests that arrive while one
    /// runs are not stacked (one waits behind it, so a burst of clicks is two checks). Nothing is
    /// asked of the network while the offers switch is off, and nothing while this hour's share of
    /// checks is used up: the facts then say when the next one may start. Nothing is installed here;
    /// the plan an offer names is installed by the person's click, through the ordinary install
    /// action.
    ///
    /// # Errors
    ///
    /// [`DesktopError::Product`] when the state file cannot be read.
    pub fn check_engine_releases(&self) -> Result<EngineFacts, DesktopError> {
        self.service.request_release_check();
        // The wait is for the check the service started, not for a request of this call's own.
        self.service.release_check_idle(RELEASE_CHECK_WAIT);
        self.engine_facts()
    }

    /// What is known of a newer version of the app: one state file, and nothing asked of anyone.
    pub fn app_update(&self) -> AppUpdate {
        self.service.app_update()
    }

    /// Asks the release page for the newest version now.
    ///
    /// # Errors
    ///
    /// [`DesktopError::Product`] when the page does not answer, or the state cannot be written.
    pub fn check_app_update(&self) -> Result<AppUpdate, DesktopError> {
        self.service.check_app_update().map_err(product_error)
    }

    /// Switches the daily look for a newer version on or off. On is the default.
    ///
    /// # Errors
    ///
    /// [`DesktopError::Product`] when the state cannot be written.
    pub fn set_app_update_automatic(&self, automatic: bool) -> Result<AppUpdate, DesktopError> {
        self.service
            .set_app_update_automatic(automatic)
            .map_err(product_error)
    }

    /// The look the app takes by itself, for a caller that asks every minute: a request goes out
    /// once a day at most, and a version is told once. A core that only attaches (the smoke, the
    /// gate) looks for nothing.
    pub fn look_for_app_update(&self) {
        if self.attach_only {
            return;
        }
        if let Some(version) = self.service.look_for_app_update() {
            self.sink
                .emit(DesktopEvent::Notice(Notice::AppUpdateAvailable { version }));
        }
    }

    /// Makes the downloaded version ready to take over: [`DesktopCore::start_app_update`] starts it
    /// once the daemon has ended.
    ///
    /// # Errors
    ///
    /// [`DesktopError::RestartBusy`] while a job of the window runs, and [`DesktopError::Product`]
    /// when there is no download, when it is not the file that was checked, or when the package's
    /// installer failed.
    pub fn begin_app_update(&self) -> Result<(), DesktopError> {
        if let Some(busy) = restart_guard::busy(None, &self.service.snapshot().jobs) {
            return Err(busy.into());
        }
        self.service.begin_app_update().map_err(product_error)
    }

    /// Starts the version [`DesktopCore::begin_app_update`] made ready, on its own; nothing when
    /// there is none.
    ///
    /// # Errors
    ///
    /// When the operating system does not start it.
    pub fn start_app_update(&self) -> std::io::Result<()> {
        self.service.start_app_update()
    }

    /// The token door's first way: Rust reads the keyring and hands the value to `sink` (the
    /// clipboard), which the webview cannot read back.
    pub fn token_copy(&self, sink: &dyn SecretSink) -> Result<(), DesktopError> {
        token::copy(sink)
    }

    /// The second way: the value, for the one component that shows it, for thirty seconds. It is
    /// redacted in every form, zeroed on drop, and never serializable.
    pub fn token_reveal(&self) -> Result<RevealedToken, DesktopError> {
        token::reveal()
    }

    /// The third way: a fresh token drawn from the operating system and stored, then taken up by
    /// the daemon at once (`POST /gateway/token`): from that moment the new key serves
    /// and the old one is refused. Nothing of the value comes back; the answer is whether the
    /// daemon took it up. A daemon that could not (an older build, one that does not answer, a
    /// keyring it could not read) checks the old key until it restarts, and the notice says so.
    pub fn token_regenerate(&self) -> Result<bool, DesktopError> {
        const TAKE_UP: &str = "/gateway/token";
        token::regenerate()?;
        let taken_up = self.client.post_empty(TAKE_UP, MUTATION_TIMEOUT).is_ok();
        if !taken_up {
            self.sink
                .emit(DesktopEvent::Notice(Notice::TokenRegenerated));
        }
        Ok(taken_up)
    }

    /// The preferences of this run, as the last `set_prefs` left them.
    pub fn prefs(&self) -> UiPrefs {
        self.prefs.get()
    }

    /// Writes `ui.toml` (atomically, privately, keeping the keys of a newer build) and then stores
    /// the values: a shell that dies between the two reads what the file says.
    ///
    /// The electricity price is not the window's to write any more: it lives in the background
    /// service (`ControlAction::SetTariff`), and the two old keys only wait to be handed over
    /// ([`energy_handover`](super::energy_handover)). The window sends the whole preferences back
    /// with every change, so the values it holds for them are replaced by the core's own: a stale
    /// copy cannot bring an old price back into the file.
    pub fn set_prefs(&self, prefs: UiPrefs) -> Result<(), DesktopError> {
        self.prefs
            .change(&self.prefs_path, |current| UiPrefs {
                energy_price: current.energy_price,
                energy_currency: current.energy_currency,
                ..prefs
            })
            .map(|_| ())
    }

    /// The file the preferences of this run live in, beside `app.toml`.
    pub fn prefs_path(&self) -> &Path {
        &self.prefs_path
    }

    /// What the shell did to the window. The poller's pace follows it, and the webview is told, so
    /// a compositor that sends nothing on a workspace change is not a silent one.
    pub fn set_window_state(&self, state: WindowState) {
        {
            let mut cell = self.window.lock_recover();
            cell.set(state);
        }
        self.sink.emit(DesktopEvent::Window(state));
        self.poll_now();
    }

    /// What a Quit now does, for the window's "Stopping" state to tell a person from: a core that
    /// only attaches leaves the daemon alone ([`StopKind::LeavesDaemon`]); any other asks it to
    /// stop, and saves a model's memory first only when the newest dashboard shows a model that
    /// will be saved ([`StopKind::SavesMemory`], see `stop_saves`).
    pub fn stop_kind(&self) -> StopKind {
        if self.attach_only {
            StopKind::LeavesDaemon
        } else if stop_saves::stop_saves_state(self.mailbox.latest().as_deref()) {
            StopKind::SavesMemory
        } else {
            StopKind::Plain
        }
    }

    /// The window is being closed on the page `fragment` (the part of its address after `#`):
    /// kept for the window that is built next.
    pub fn remember_route(&self, fragment: Option<&str>) {
        self.route.remember(fragment);
    }

    /// The page the last window closed on, if it was one the app knows how to open again.
    pub fn route(&self) -> Option<String> {
        self.route.recall()
    }

    /// Where the connection stands, once the poller has settled a first state; `None` before. The
    /// poller publishes a change only, and a window that was built after the old one went away has
    /// not heard the changes that came while it was gone: the page asks for the state when it
    /// reports that it has painted, and is answered with this.
    pub fn connection_known(&self) -> Option<ConnectionState> {
        self.connection.lock_recover().announced_state()
    }

    /// Where the daemon answers.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Whether the daemon is a child this core started and still holds. The tray's icon and a
    /// force stop both depend on it: a daemon this shell did not start is not its to kill, and one
    /// that has exited is nobody's.
    pub fn owns_daemon(&self) -> bool {
        self.daemon
            .lock_recover()
            .as_ref()
            .is_some_and(DaemonChild::is_owned)
    }

    /// Whether this core is only the window of a daemon that the tray app owns: a start that found
    /// `app.lock` held and a daemon that answers (`start::Seat`). Such a core holds no lock, starts,
    /// stops and touches no daemon (it attaches only, as `DesktopOptions::attach_only` does), and
    /// its login entry stays the tray app's. The shell builds no tray icon for it and ends the
    /// process when the window closes, because the tray app is the icon and the owner.
    pub fn window_only(&self) -> bool {
        self._lock.is_none()
    }

    /// The state of the connection, as the poller last reported it.
    pub fn connection(&self) -> ConnectionState {
        self.connection.lock_recover().state()
    }

    /// A shutdown the operating system asked for: `SIGTERM` for the shell, the sign of a session
    /// that is ending. The shell's own Quit button asks on its thread.
    pub fn shutdown_requested(&self) -> bool {
        crate::platform::signals::SHUTDOWN.load(Ordering::SeqCst)
    }

    /// Starts the daemon again after it has gone — the recovery the page head offers, and the
    /// tray's "Start" — the way `DaemonChild::start` does: attach to one that answers, else spawn
    /// the idle one and own it. A daemon this core already owns and that still runs is left
    /// alone. Never from an attach-only shell, never once a quit has begun, and never without a
    /// catalog to start it on ([`DesktopError::CatalogMissing`]). A Quit or Force stop that begins
    /// while the daemon is starting stops it as well (see `keep_unless_stopping`); the answer is
    /// then the outcome of that stop, `Ok` when the daemon is gone again.
    pub fn start_daemon(&self) -> Result<(), DesktopError> {
        if self.attach_only {
            return Err(DesktopError::NoDaemonStart {
                reason: "this window was opened to attach only: it never starts a daemon",
            });
        }
        let _one_at_a_time = self.idle.gate();
        self.start_gated()
    }

    /// The start itself, for a caller that holds the gate of `idle`.
    fn start_gated(&self) -> Result<(), DesktopError> {
        let started = self.idle.start_gated(&|| false);
        if started.is_ok() {
            // the daemon of this start runs on the catalog `app.toml` names (it is the file its
            // command carries), or answers with a catalog of its own: look again, so the service
            // is bound to the daemon there is now, and not to the one that is gone
            self.link.look(&self.client);
            self.poll_now();
        }
        started
    }

    /// Stops the daemon and starts it again: the window offers it after a new gateway key, which
    /// a running daemon reads only when it starts. Every precondition is checked first, with the
    /// daemon still running (`restart_may_stop`): a refusal changes nothing. Then the daemon is asked
    /// to shut down and waited for as a Quit waits ([`QUIT_TIMEOUT`]; at the deadline a daemon this
    /// core owns is killed with its model groups), then the idle daemon is started the way
    /// [`DesktopCore::start_daemon`] starts it, on the same gate, so a start and a restart cannot
    /// interleave. A daemon this core only attached to is replaced by the core's own only if it
    /// runs the catalog of `app.toml`. The model it served is loaded again only when
    /// `[settings].load_last_model` says so, and not when the owner unloaded it.
    ///
    /// # Errors
    ///
    /// [`DesktopError::NoDaemonStart`] for an attach-only shell (which never stops or starts a
    /// daemon) and once a quit has begun, [`DesktopError::CatalogMissing`] when there is no catalog
    /// to start the daemon on, [`DesktopError::RestartBusy`] while a GPU lease is held or a switch,
    /// a context probe or a job of the window is under way, [`DesktopError::RestartOtherCatalog`]
    /// and [`DesktopError::RestartCatalogUnknown`] for a daemon that is not this core's and does not
    /// run the catalog of `app.toml`, and [`DesktopError::Daemon`] when the stop or the start
    /// fails.
    pub fn restart_daemon(&self) -> Result<(), DesktopError> {
        if self.attach_only {
            return Err(DesktopError::NoDaemonStart {
                reason: "this window was opened to attach only: it never stops or starts a daemon",
            });
        }
        let _one_at_a_time = self.idle.gate();
        if self.exit.begun() {
            return Err(DesktopError::NoDaemonStart {
                reason: "Inference Brain is stopping",
            });
        }
        self.restart_may_stop()?;
        let started = Instant::now();
        if let Some(daemon) = self.take_daemon() {
            self.stop_handle(daemon, started, started + QUIT_TIMEOUT)?;
        }
        self.start_gated()
    }

    /// Everything a restart needs before it stops anything, so that a refusal leaves the daemon
    /// running: there is a catalog to start the new daemon on, the daemon that answers is one the
    /// new daemon may replace (see `CatalogLink::restart_door`), and nothing is under way that a
    /// stop would cut off (see `restart_guard`: a GPU lease, a switch, a context probe, a job of the
    /// window).
    fn restart_may_stop(&self) -> Result<(), DesktopError> {
        if let Some(blocked) = start::catalog_blocked(&self.app()) {
            return Err(blocked.into());
        }
        let jobs = self.service.snapshot().jobs;
        if let Some(busy) = restart_guard::busy(self.mailbox.latest().as_deref(), &jobs) {
            return Err(busy.into());
        }
        self.link.restart_door(&self.client)
    }

    /// Asks the daemon to shut down and waits for its exit up to `timeout`: at the deadline the
    /// model groups and a daemon this core owns are killed; a daemon it only attached to is
    /// waited for, and its own bound answers the caller (AD-4). Runs on the caller's thread — the
    /// shell gives it one — and [`DesktopCore::force_quit`] from another thread brings the
    /// deadline to now. A second call, while one is under way or after one has ended, is
    /// [`DesktopError::AlreadyStopping`].
    pub fn quit(&self, timeout: Duration) -> Result<(), DesktopError> {
        let started = Instant::now();
        let end = started + timeout;
        if !self.exit.begin(end) {
            return Err(DesktopError::AlreadyStopping);
        }
        let _ends = Stopping(&self.exit);
        self.stop(started, end)
    }

    /// The way out of a stop that never finishes, from any thread. Called while a quit waits, it
    /// brings that wait to its deadline at once and returns when the kill is done; called alone,
    /// it stops the poller and kills the daemon this core owns, asking for nothing and waiting
    /// for no exit. A daemon this core does not own is left alone.
    pub fn force_quit(&self) {
        self.exit.force();
        let now = Instant::now();
        if self.exit.begin(now) {
            let _ends = Stopping(&self.exit);
            // best effort: a force stop reports to no window, and kills only what it owns
            let _ = self.stop(now, now);
        } else {
            self.exit.wait_finished(FORCE_WAIT);
        }
    }

    /// Asks the poller for the next read now: after any mutation, as the tray's `poll_soon` does.
    pub fn poll_now(&self) {
        if let Some(poller) = self.poller.lock_recover().as_ref() {
            poller.wake_now();
        }
    }

    /// The tray as data: the icon, the tooltip and the menu of the newest dashboard, with the state
    /// of the "Start at login" toggle in it. No dashboard is the state of a run whose daemon is not
    /// there, which is what the tray shows before the first poll answers.
    pub fn tray_state(&self) -> TrayState {
        let autostart = self.autostart();
        match self.mailbox.latest() {
            Some(view) => tray::tray_state(&view, autostart),
            None => tray::tray_state_without_daemon(autostart),
        }
    }

    /// Whether "Start at login" is on, as `app.toml` of this run says.
    pub fn autostart(&self) -> bool {
        self.autostart.shown().on
    }

    /// Why "Start at login" is not on although its setting is, when that is so.
    pub fn autostart_issue(&self) -> Option<AutostartIssue> {
        self.autostart.shown().issue.map(AutostartIssue::from)
    }

    /// Turns "Start at login" on or off. The entry names this executable with `--autostart` (the
    /// shell is a program of its own, not a subcommand of the command line), and `app.toml` records
    /// the toggle for a session that reads no entry.
    ///
    /// The whole of one toggle runs under `autostart_gate`: the copy of `app.toml`, the write of the
    /// entry, the write of the file and the recorded value. The tray's click worker and the window's
    /// blocking pool reach this call from two threads, and the tray's entry is a read of
    /// `autostart` followed by a write of its opposite: without one owner the entry, the file and
    /// the value a person is shown can end up as the work of two toggles. No data lock is held
    /// across the writes — the `app` cell is taken twice, for the copy and for the answer, and the
    /// gate guards the sequence, not the state.
    ///
    /// # Errors
    ///
    /// [`DesktopError::Autostart`] when the entry or the file cannot be written. A failure leaves
    /// the config cell and the recorded value where they were.
    pub fn set_autostart(&self, enabled: bool) -> Result<(), DesktopError> {
        let _one_toggle_at_a_time = self.autostart_gate.lock_recover();
        let mut app = self.app();
        let entry = open::Entry {
            target: &self.login,
            dir: &self.autostart_dir,
        };
        open::set_autostart(enabled, &mut app, &self.app_config, &entry)?;
        *self.app.lock_recover() = app;
        self.autostart.recorded(enabled);
        Ok(())
    }

    /// A test's door onto the gate of one toggle: the guard it holds keeps
    /// [`DesktopCore::set_autostart`] outside the copy, the writes and the recorded value, so a
    /// test can see that the whole of a toggle is one owner's work. The test that uses it is the
    /// unix one, whose subject is an XDG entry and a file.
    #[cfg(all(test, unix))]
    pub(crate) fn hold_one_toggle(&self) -> std::sync::MutexGuard<'_, ()> {
        self.autostart_gate.lock_recover()
    }

    /// The folder of the logs: where the daemon writes, where the shell's own `desktop.log` goes
    /// ([`shell_log`](super::shell_log)), and what [`DesktopCore::open_logs`] shows.
    pub fn log_dir(&self) -> PathBuf {
        self.app().log_dir
    }

    /// The folder of the logs, in the file manager of the desktop: a window of the owner, opened
    /// detached and left open when the shell quits.
    pub fn open_logs(&self) -> Result<(), DesktopError> {
        open::open_logs(&self.app())
    }

    /// The models folder of this PC, in the file manager of the desktop: the folder the product
    /// resolves for the catalog this core edits (`models_dir_of`, read from the core's own
    /// snapshot), so the row the person reads and the folder that opens are the same path and the
    /// window names none of it.
    pub fn open_models_folder(&self) -> Result<(), DesktopError> {
        let snapshot = self.product_snapshot();
        let folder = models_dir_of(&snapshot.paths, &snapshot.catalog.settings);
        open::open_models_folder(&folder)
    }

    /// The last lines of one crash folder: the folder the status names in `last_crash_log_dir`,
    /// which is the only path a window has of one. See [`crash`]: it opens only a folder of this
    /// install's own log directory, only its `raw-logs.json`, bounded, and answers the last twenty
    /// lines of the backend's standard error that look like trouble. Nothing is written, and no
    /// daemon is asked, so this answers with the daemon gone.
    ///
    /// # Errors
    ///
    /// [`DesktopError::Refused`] for a path that is not a crash folder of this install, for a
    /// folder or a `raw-logs.json` that is not there, for a file past the bound, and for a
    /// document the product did not write.
    pub fn crash_summary(&self, path: &str) -> Result<CrashSummary, DesktopError> {
        crash::crash_summary(&self.log_dir(), Path::new(path))
    }

    /// One crash folder, in the file manager of the desktop: the same door as the read, so the
    /// window is only ever shown a folder of this install's own log directory. The folder is the
    /// owner's window and outlives the shell (`open`, the rule 6 boundary); the daemon is never
    /// started from here.
    ///
    /// # Errors
    ///
    /// [`DesktopError::Refused`] for a path the read's rule refuses, [`DesktopError::Open`] when
    /// the desktop has no file manager to open.
    pub fn open_crash_folder(&self, path: &str) -> Result<(), DesktopError> {
        let folder = crash::crash_folder(&self.log_dir(), Path::new(path), "open_crash_folder")?;
        open::open_crash_folder(&folder)
    }

    /// A link the window was asked to navigate to, in the system browser: a web address only.
    pub fn open_external(&self, url: &str) -> Result<(), DesktopError> {
        open::open_url(url)
    }

    /// A terminal running `ib tui` on the socket of this run.
    pub fn open_terminal_dashboard(&self) -> Result<(), DesktopError> {
        let app = self.app();
        open::open_terminal_dashboard(&app, &self.control)
    }

    /// A terminal running `ib hibernation settings`: the limits have a screen in the terminal, and
    /// the window has none of their own yet.
    pub fn open_hibernation_settings(&self) -> Result<(), DesktopError> {
        let app = self.app();
        open::open_hibernation_settings(&app, &self.control)
    }

    /// Loads one model at the daemon's own default preset: the tray's "Start model", "Wake model"
    /// and a choice from its list are this one call, and the job's progress is a product event.
    pub fn start_model(&self, model: &str) -> Result<(), DesktopError> {
        self.dispatch(ProductAction::Control {
            command: ControlAction::StartModel {
                model: model.to_owned(),
                preset: crate::protocol::requests::DEFAULT_PRESET.to_string(),
                port: None,
                override_preflight: false,
            },
        })
        .map(|_job| ())
    }

    /// Pauses model loading and unloads the model that runs, or allows loads again; the window and
    /// the menu are refreshed.
    pub fn set_model_loading_paused(&self, paused: bool) -> Result<(), DesktopError> {
        const MODEL_LOADING: &str = "/model-loading";
        self.client
            .post_text(
                MODEL_LOADING,
                &crate::protocol::to_value(
                    &crate::protocol::requests::ModelLoadingRequest::pause_and_unload(paused),
                ),
                MUTATION_TIMEOUT,
            )
            .map_err(|source| DesktopError::Control {
                path: MODEL_LOADING.to_owned(),
                source: DesktopError::cause(source),
            })?;
        self.poll_now();
        Ok(())
    }

    /// Takes the GPU back from the holder of a lease and asks the poller to show the answer.
    pub fn revoke_lease(&self) -> Result<(), DesktopError> {
        const LEASE: &str = "/lease/revoke";
        self.client
            .post_empty(LEASE, MUTATION_TIMEOUT)
            .map_err(|source| DesktopError::Control {
                path: LEASE.to_owned(),
                source: DesktopError::cause(source),
            })?;
        self.poll_now();
        Ok(())
    }

    /// The `app.toml` of this run as it stands: a copy, so that no lock is ever held across a
    /// spawn, a read of the socket, or the write of the file (rule 2).
    fn app(&self) -> AppConfig {
        self.app.lock_recover().clone()
    }

    /// The stop itself: the poller ends first (a dying daemon's missed polls are not news), then
    /// the daemon, then the window is told the connection is gone. A forced stop does not wait for
    /// the poller's last read before it kills.
    fn stop(&self, started: Instant, end: Instant) -> Result<(), DesktopError> {
        self.signal_poller();
        if !self.exit.forced() {
            self.join_poller();
        }
        let outcome = self.stop_daemon(started, end);
        self.join_poller();
        self.set_connection(ConnectionState::Gone);
        outcome
    }

    fn signal_poller(&self) {
        if let Some(poller) = self.poller.lock_recover().as_ref() {
            poller.request_stop();
        }
    }

    fn join_poller(&self) {
        let poller = self.poller.lock_recover().take();
        if let Some(poller) = poller {
            poller.stop();
        }
    }

    /// Takes the daemon out of its cell and stops it by `end`, or at once if the stop is forced
    /// (the deadline is then `started`, an instant that has passed, so the wait's next look sees
    /// it). The lock is not held across the shutdown request or the wait for the exit. A daemon
    /// that answers while the cell is empty (the one we owned exited and another took its place)
    /// is still asked to go: a Quit must not leave a supervisor or its model behind.
    fn stop_daemon(&self, started: Instant, end: Instant) -> Result<(), DesktopError> {
        if self.attach_only {
            // `--attach-only` never starts, stops or touches a daemon of the user's (the smoke and
            // the gate run the shell so): its Quit ends the window, with the poller stopped
            // above, and asks the daemon for nothing.
            return Ok(());
        }
        let Some(daemon) = self.take_daemon() else {
            return Ok(());
        };
        self.stop_handle(daemon, started, end)
    }

    /// Stops the daemon of a handle that is in no cell: asks it to shut down unless the stop is
    /// forced, and waits for its exit until `end`, or until `started` once forced.
    fn stop_handle(
        &self,
        daemon: DaemonChild,
        started: Instant,
        end: Instant,
    ) -> Result<(), DesktopError> {
        self.exit.stop_handle(daemon, started, end)
    }

    /// The daemon of the cell, else an attached handle to one that answers on the socket.
    fn take_daemon(&self) -> Option<DaemonChild> {
        let held = self.daemon.lock_recover().take();
        held.or_else(|| {
            ControlClient::new(&self.socket)
                .ping()
                .then(|| DaemonChild::attached(&self.socket))
        })
    }

    /// The state of the connection, published when it changed: a window that is told "lost" must
    /// be told "gone" too, at the end of a quit as well as in a poll.
    fn set_connection(&self, state: ConnectionState) {
        let tell = self.connection.lock_recover().settle(state);
        if tell {
            self.sink.emit(DesktopEvent::Connection(state));
        }
    }

    /// One read of the socket, as text, with the route in the error that names it.
    pub(super) fn read_text(&self, path: &str) -> Result<String, DesktopError> {
        self.client
            .get_text(path, READ_TIMEOUT)
            .map_err(|source| DesktopError::Unreachable {
                path: path.to_owned(),
                source: DesktopError::cause(source),
            })
    }
}

impl Drop for DesktopCore {
    /// A core that goes out of scope stops its poller thread, and releases the `app.lock`. It
    /// blocks for at most one read timeout of the daemon (three seconds) plus one wake: the poll
    /// answers on its own, and the wake is a channel send. A start of the first daemon that the
    /// thread is in is cancelled within 100 ms of its next look (a ping on a silent socket can hold that look for up to three seconds) and kills the daemon it spawned, so it adds that kill
    /// and no more. Quit is the path that also stops the daemon; dropping the core is the guard for
    /// every path that did not get there.
    fn drop(&mut self) {
        self.join_poller();
    }
}

impl std::fmt::Debug for DesktopCore {
    /// The shell's state, and nothing of the token door's: no value, no keyring answer, and no
    /// preference that holds one.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let connection = self.connection();
        let prefs = self.prefs.get();
        formatter
            .debug_struct("DesktopCore")
            .field("socket", &self.socket)
            .field("owns_daemon", &self.owns_daemon())
            .field("connection", &connection)
            .field("prefs_path", &self.prefs_path)
            .field("prefs", &prefs)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod serving_state_tests {
    //! The one rule the window's version probe and the device check share (`serving_state_of`),
    //! asked in every state the connection and the dashboard make: the probe runs only on the
    //! affirmative "no model serves", and waits while the answer is unknown.

    use super::super::dashboard::{DashboardView, ServingState};
    use super::super::events::ConnectionState;
    use super::super::poller::{Link, Mailbox};
    use super::serving_state_of;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    fn view(state: &str) -> DashboardView {
        DashboardView::from_json(&json!({
            "status": {
                "state": state,
                "startup": { "state": "idle" },
                "transition": { "phase": "idle", "state": "idle" },
            },
        }))
        .expect("a document")
    }

    /// A connection the window has been told: `announced` set, the state as given.
    fn announced(state: ConnectionState) -> Mutex<Link> {
        let mut link = Link::default();
        link.settle(state);
        Mutex::new(link)
    }

    #[test]
    fn no_announcement_yet_holds_the_probe() {
        let mailbox = Mailbox::default();
        let connection = Mutex::new(Link::default());
        let state = serving_state_of(&mailbox, &connection);
        assert_eq!(
            state,
            ServingState::Unknown,
            "the window has not answered yet"
        );
        assert!(state.holds_probe(), "it waits for the background service");
    }

    #[test]
    fn gone_with_no_view_serves_no_model() {
        let mailbox = Mailbox::default();
        let connection = announced(ConnectionState::Gone);
        let state = serving_state_of(&mailbox, &connection);
        assert_eq!(state, ServingState::NotServing);
        assert!(
            !state.holds_probe(),
            "the probe may run: no daemon serves a model"
        );
    }

    #[test]
    fn a_view_that_says_stopped_serves_no_model() {
        let mailbox = Mailbox::default();
        mailbox.publish(Arc::new(view("stopped")));
        let connection = announced(ConnectionState::Connected);
        let state = serving_state_of(&mailbox, &connection);
        assert_eq!(state, ServingState::NotServing);
        assert!(!state.holds_probe());
    }

    #[test]
    fn a_view_that_says_running_serves_a_model() {
        let mailbox = Mailbox::default();
        mailbox.publish(Arc::new(view("running")));
        let connection = announced(ConnectionState::Connected);
        let state = serving_state_of(&mailbox, &connection);
        assert_eq!(state, ServingState::Serving);
        assert!(state.holds_probe());
    }

    #[test]
    fn connected_without_a_view_yet_holds_the_probe() {
        let mailbox = Mailbox::default();
        let connection = announced(ConnectionState::Connected);
        let state = serving_state_of(&mailbox, &connection);
        assert_eq!(
            state,
            ServingState::Unknown,
            "the daemon answers but has not said what serves"
        );
        assert!(state.holds_probe());
    }
}
