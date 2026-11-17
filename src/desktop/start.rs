//! The start of a core, in the order that never leaves a daemon without an owner.
//!
//! [`prepare`] does everything that cannot leave a process behind: read `app.toml`, take the
//! per-user `app.lock`, find out whether a daemon answers, read `ui.toml` and open the product
//! service. Only then does [`open_daemon`] attach to the daemon or spawn the idle one, and from
//! that moment a failure goes through [`Spawned`], which stops a daemon this call started before
//! the lock is released. The lock is the last thing a failed start lets go of.
//!
//! Whoever holds the lock owns the daemon, and a window never competes with the tray app for it:
//! a start that finds the lock held and a daemon that answers on the socket is **that owner's
//! window** ([`Seat::WindowOnly`]). It takes no lock (`Prepared::guard` is `None`, which the core
//! reports as `DesktopCore::window_only`, and which is how the shell knows to build no tray icon of
//! its own and to end with the window), attaches only (it starts, stops and touches no daemon,
//! whatever its flags say) and keeps the login entry the tray app's. A held lock with no daemon
//! behind it is still the refusal `AlreadyRunning`: there is nothing to be a window of, and the
//! owner is starting or has failed to.
//!
//! The product service is opened on the catalog of `app.toml` — the file the daemon is started
//! with, [`AppConfig::catalog_path`] — so an edit from the window lands in the catalog the daemon
//! runs. A daemon that answers on the socket names its own catalog there (`configuration.catalog_path`
//! of `GET /status`), and the core points the service at that file before its first snapshot
//! and again at the door of every catalog write, so a window that attached to a daemon edits **that**
//! daemon's catalog and never a file of its own data root. It makes no catalog: a file that
//! is not there is the snapshot's `catalog_state`, and [`open_daemon`] starts no daemon for it, nor
//! for one that holds no model (the daemon cannot load either) until the setup has made it good:
//! the setup's first write makes the starter catalog (`catalog_link`), at the file `app.toml`
//! names or, when it names none, in the directory that holds `app.toml` and never in the working
//! directory (`AppConfig::with_product_catalog`, pinned into `app.toml` by that first write), and
//! its first model starts the daemon (`idle_start`, `core::first_run`). Its other files (runtimes,
//! models, staging, job logs, product state) stay under the product root: they are the product's,
//! not the daemon's.

use super::energy_handover::Handover;
use super::error::DesktopError;
use super::events::Notice;
use super::login_watch::LoginWatch;
use super::open::{Entry, LoginTarget, make_entry_at_start};
use super::poller::Paces;
use super::prefs::{self, PrefsCell, UiPrefs};
use super::shell_log;
use crate::app::autostart::Origin;
use crate::app::config::{self, AppConfig};
use crate::app::daemon_child::DaemonChild;
use crate::app::error::AppError;
use crate::app::lock;
use crate::platform::session::{Reading, Session};
use crate::product::{ProductPaths, ProductService};
use crate::protocol::client::ControlClient;
use std::ffi::OsStr;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long `start` waits for the attach of the product service to answer: its probe is bound to
/// three seconds, and the job runs behind the service's serial worker. A job that is still open
/// after this is not a failed start: the poller attaches again when the connection is up.
pub(super) const ATTACH_BUDGET: Duration = Duration::from_secs(6);
/// The lock the desktop app and the tray app share, in the app's state directory.
const APP_LOCK: &str = "app.lock";
/// The environment variable that names the control binary, as the launcher's script uses it.
const CONTROL_BIN_ENV: &str = "INFERENCE_BRAIN_CONTROL_BIN";
/// How long a failed start waits for the daemon it started to stop before it kills it.
const CLEANUP_DEADLINE: Duration = Duration::from_secs(5);

/// What a test chooses and a production start leaves alone (rule 16: a test must not take the
/// owner's lock, write the owner's `ui.toml`, open the owner's product root or poll at the pace of
/// a person).
#[derive(Clone, Debug)]
pub(crate) struct Tuning {
    /// The directory of the `app.lock` of this run: the app's state directory by default.
    pub(crate) state_dir: Option<PathBuf>,
    /// The root of the product's files: the per-user data directory by default.
    pub(crate) data_root: Option<PathBuf>,
    /// The directory of the "Start at login" entry: the session's XDG autostart directory by
    /// default.
    pub(crate) autostart_dir: Option<PathBuf>,
    /// Where the program of the entry is from: judged from its path and the environment by
    /// default. A test names `Origin::Installed`: its program is a build, which writes no entry.
    pub(crate) origin: Option<Origin>,
    /// The working directory a catalog is looked for in when `app.toml` names none: by default the
    /// process's for a build and none for an installed copy (`catalog_working_dir`).
    pub(crate) working_dir: Option<PathBuf>,
    /// How the session is read (does it run XDG autostart entries?): the system's by default,
    /// which a test process cannot read. A test names the session it stands in.
    pub(crate) session: Option<fn() -> Reading>,
    /// How long a start of the daemon waits for it to answer: ten seconds by default. A test that
    /// needs a start that does not end on its own makes it long.
    pub(crate) start_timeout: Option<Duration>,
    /// Where the lines of the hand-over of an older price go: the shell's log (`shell_log::note`)
    /// by default. That log is the process's own and is started once, so a test names a place of
    /// its own.
    pub(crate) say: Option<fn(&str)>,
    /// The paces of the poller.
    pub(crate) paces: Paces,
    /// Whether a daemon of this core that died is started again on its own (`revive`):
    /// yes by default. The harness of the tests that kill their daemon to watch the exit says no.
    pub(crate) revive: bool,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            state_dir: None,
            data_root: None,
            autostart_dir: None,
            origin: None,
            working_dir: None,
            session: None,
            start_timeout: None,
            say: None,
            paces: Paces::DOCUMENTED,
            revive: true,
        }
    }
}

/// What a run holds of the per-user `app.lock`.
enum Seat {
    /// The lock is this run's: it owns the daemon, and a failed start lets it go last.
    Holds(File),
    /// The tray app holds it and its daemon answers: this run is that owner's window.
    WindowOnly,
}

/// Everything that is known and held before a process is started.
pub(super) struct Prepared {
    pub(super) app: AppConfig,
    /// The `app.toml` of this run: the file the "Start at login" toggle writes.
    pub(super) app_config: PathBuf,
    /// What the toggle's entry starts: this window, or the tray app when it owns the daemon.
    pub(super) login: LoginTarget,
    /// The directory the toggle's entry is written to.
    pub(super) autostart_dir: PathBuf,
    pub(super) control: PathBuf,
    /// Never start, stop or touch a daemon: asked for (`DesktopOptions::attach_only`), or the
    /// window of a daemon that the tray app owns.
    pub(super) attach_only: bool,
    pub(super) prefs_path: PathBuf,
    pub(super) prefs: UiPrefs,
    pub(super) notices: Vec<Notice>,
    pub(super) service: ProductService,
    /// How long opening the service took: the hardware inventory and the catalog
    /// (`timing::StartTimes::service_open`).
    pub(super) service_open: Duration,
    /// How long a start of the daemon waits for its answer, and whether a daemon that died is
    /// started again (`Tuning::start_timeout`, `Tuning::revive`).
    pub(super) idle: super::idle_start::IdleTuning,
    /// The session the login entry is read by (`Tuning::session`).
    pub(super) session: Option<fn() -> Reading>,
    /// Where the hand-over of an older price says what it did (`Tuning::say`).
    pub(super) say: Option<fn(&str)>,
    /// Last: the lock is released after everything above has gone. `None` for the window of a
    /// daemon the tray app owns (it holds the lock).
    pub(super) guard: Option<File>,
}

impl Prepared {
    /// Where the entry lives and what it starts.
    fn entry(&self) -> Entry<'_> {
        Entry {
            target: &self.login,
            dir: &self.autostart_dir,
        }
    }

    /// What the poller reads and shows besides the daemon: "Start at login" (see [`Prepared::start_login`]),
    /// the preferences of this run as the one cell the core and the poller share, and the hand-over of
    /// an older electricity price that the poller offers every dashboard to.
    pub(super) fn start_shared(&self) -> (Arc<LoginWatch>, Arc<PrefsCell>, Arc<Handover>) {
        let prefs = Arc::new(PrefsCell::new(self.prefs));
        let handover = Handover::saying(
            &self.app.socket,
            self.prefs_path.clone(),
            Arc::clone(&prefs),
            self.say.unwrap_or(shell_log::note),
        );
        (Arc::new(self.start_login()), prefs, Arc::new(handover))
    }

    /// What the shell shows of "Start at login", read at every poll. A shell that owns its daemon
    /// first makes the entry the setting promises (`open::make_entry_at_start`); one that only
    /// attaches writes nothing.
    pub(super) fn start_login(&self) -> LoginWatch {
        if !self.attach_only {
            make_entry_at_start(&self.app, &self.entry());
        }
        let watch = LoginWatch::new(
            self.app_config.clone(),
            self.autostart_dir.clone(),
            self.login.clone(),
            self.app.autostart,
        );
        match self.session {
            Some(read) => watch.in_session(Session::reading(read)),
            None => watch,
        }
    }
}

/// The entry a run writes: its own window's line when it owns the daemon, the tray app's when it is
/// that tray's window.
fn login_target(window_only: bool, exe: PathBuf, control: &Path, tuning: &Tuning) -> LoginTarget {
    let origin = |program: &Path| tuning.origin.unwrap_or_else(|| Origin::of_process(program));
    if window_only {
        LoginTarget::tray_app(control.to_path_buf(), origin(control))
    } else {
        let origin = origin(&exe);
        LoginTarget::this_window(exe, origin)
    }
}

/// Where a catalog from an earlier run is looked for when `app.toml` names none. An installed copy
/// reads only its own profile: the directory it was started from is the command line's
/// (`./inference-brain.models.toml`), so it stands for the directory of `app.toml`. A
/// build, which runs from a checkout, keeps looking in the process's working directory.
fn catalog_working_dir(tuning: &Tuning, app_config: &Path, exe: &Path) -> PathBuf {
    if let Some(dir) = &tuning.working_dir {
        return dir.clone();
    }
    let origin = tuning.origin.unwrap_or_else(|| Origin::of_process(exe));
    match (origin, app_config.parent()) {
        (Origin::Installed, Some(own)) => own.to_path_buf(),
        _ => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    }
}

/// The first half of a start: nothing here leaves a process behind.
pub(super) fn prepare(
    options: super::core::DesktopOptions,
    tuning: &Tuning,
) -> Result<Prepared, DesktopError> {
    let app_config = options.app_config.unwrap_or_else(config::app_config_path);
    let app = AppConfig::load(&app_config).map_err(|source| DesktopError::Config {
        path: app_config.clone(),
        source: DesktopError::cause(source),
    })?;
    let exe = std::env::current_exe().map_err(|source| DesktopError::LocateBinary {
        source: DesktopError::cause(source),
    })?;
    // a catalog `app.toml` does not name is made beside it, never in the working directory
    let working_dir = catalog_working_dir(tuning, &app_config, &exe);
    let app = app.with_product_catalog(&app_config, &working_dir);
    if options.autostart_launch && !app.autostart {
        return Err(DesktopError::AutostartDisabled);
    }
    let control = options.control_binary.unwrap_or_else(control_binary);
    let (guard, window_only) = match take_seat(tuning.state_dir.as_deref(), &app)? {
        Seat::Holds(guard) => (Some(guard), false),
        Seat::WindowOnly => (None, true),
    };
    if options.attach_only && !window_only && !ControlClient::new(&app.socket).ping() {
        // the config is read no more after this refusal: its socket is the whole answer
        return Err(DesktopError::NothingToAttach { socket: app.socket });
    }
    let login = login_target(window_only, exe, &control, tuning);
    let prefs_path = UiPrefs::path_for(&app_config);
    let (prefs, notices) = prefs::load(&prefs_path);
    let opening = Instant::now();
    let service = open_service(tuning.data_root.as_deref(), &app, &control)?;
    let service_open = opening.elapsed();
    Ok(Prepared {
        app,
        app_config,
        login,
        autostart_dir: tuning
            .autostart_dir
            .clone()
            .unwrap_or_else(config::xdg_autostart_dir),
        control,
        attach_only: options.attach_only || window_only,
        prefs_path,
        prefs,
        notices,
        service,
        service_open,
        idle: super::idle_start::IdleTuning {
            timeout: tuning.start_timeout,
            revive: tuning.revive,
        },
        session: tuning.session,
        say: tuning.say,
        guard,
    })
}

/// Attaches to a daemon that answers, or starts the idle one and owns it. `DaemonChild::start`
/// chooses the way the tray app's does (AD-4), and the handle itself says which it was
/// ([`DaemonChild::is_owned`]); an attach-only start never spawns.
pub(super) fn open_daemon(prepared: &Prepared) -> Result<Spawned, DesktopError> {
    if prepared.attach_only {
        return Ok(Spawned(Some(DaemonChild::attached(&prepared.app.socket))));
    }
    if catalog_blocks_spawn(&prepared.app).is_some() {
        // a start without a catalog that a daemon can load (none, or none with a model yet) is the
        // snapshot's `catalog_state` and the setup's business, not a failed start
        return Ok(Spawned(None));
    }
    let daemon =
        DaemonChild::start(&prepared.app, &prepared.control).map_err(DesktopError::daemon_start)?;
    Ok(Spawned(Some(daemon)))
}

/// Why the daemon of this run cannot be started on its catalog: the file is not there, or it holds
/// no model. The daemon exits during its start in both cases (it cannot load a default model that
/// is not a row), so none is started; the setup makes both good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Blocked {
    /// There is no file at the path: a first run, or a mistyped `config`.
    Missing(PathBuf),
    /// The file is there and holds no model: the setup made its starter and has no model yet.
    Unconfigured(PathBuf),
}

impl From<Blocked> for DesktopError {
    fn from(blocked: Blocked) -> Self {
        match blocked {
            Blocked::Missing(path) => Self::CatalogMissing { path },
            Blocked::Unconfigured(path) => Self::CatalogUnconfigured { path },
        }
    }
}

/// The catalog a daemon would be started on, when it cannot be loaded and no daemon answers: none
/// is started. `None` when the catalog can be loaded, and when a daemon answers on the socket (it
/// is attached to, and its catalog is its own).
pub(super) fn catalog_blocks_spawn(app: &AppConfig) -> Option<Blocked> {
    catalog_blocked(app).filter(|_| !ControlClient::new(&app.socket).ping())
}

/// What stops a daemon of this run from starting on its catalog — whether a daemon answers or
/// not. A restart asks it before it stops the daemon that answers: a daemon that is stopped for a
/// start that cannot be made leaves nothing running. A file that does not parse is not blocked
/// here: the daemon's own words for it are the ones to show.
pub(super) fn catalog_blocked(app: &AppConfig) -> Option<Blocked> {
    let catalog = app.catalog_path();
    let Ok(text) = std::fs::read_to_string(&catalog) else {
        return (!catalog.exists()).then_some(Blocked::Missing(catalog));
    };
    (crate::product::catalog_holds_a_model(&text) == Some(false))
        .then_some(Blocked::Unconfigured(catalog))
}

/// A daemon this start opened and nobody owns yet. Dropped, it stops a daemon it started: a
/// failure later in `start` must not leave one running, unreaped, with the lock released.
/// A daemon it only attached to is never touched.
pub(super) struct Spawned(Option<DaemonChild>);

impl Spawned {
    /// Whether there is a daemon to attach the product service to: none is started for a catalog
    /// that is not there.
    pub(super) fn holds_a_daemon(&self) -> bool {
        self.0.is_some()
    }

    /// The daemon, now owned by a core: the cell it goes into is an `Option` too.
    pub(super) fn release(mut self) -> Option<DaemonChild> {
        self.0.take()
    }

    #[cfg(all(test, unix))]
    pub(super) fn of(daemon: DaemonChild) -> Self {
        Self(Some(daemon))
    }
}

impl Drop for Spawned {
    fn drop(&mut self) {
        let Some(daemon) = self.0.take() else { return };
        if daemon.is_owned() {
            // best effort: the start already failed, and its error is what the caller sees
            let _ = daemon.quit(CLEANUP_DEADLINE);
        }
    }
}

/// The lock that keeps one desktop app per user, in the state directory of this run.
///
/// The path is the tray app's own: `app.lock` under the app's state directory. A run that names
/// its state directory — a test, a portable install — takes its lock there, so no test of the core
/// touches the lock of the owner of the session.
fn take_lock(state_dir: Option<&Path>) -> Result<File, DesktopError> {
    let state_dir = state_dir.map_or_else(config::app_state_dir, Path::to_path_buf);
    let path = state_dir.join(APP_LOCK);
    match lock::acquire(&path) {
        Ok(guard) => Ok(guard),
        Err(AppError::AlreadyRunning { .. }) => Err(DesktopError::AlreadyRunning { path }),
        Err(source) => Err(DesktopError::App {
            path,
            source: DesktopError::cause(source),
        }),
    }
}

/// The seat of this run: the lock, or the place of a window beside the owner that holds it.
///
/// A held lock and a daemon that answers is the tray app and its daemon (a second window of the
/// shell is turned to the first by the single-instance plugin before it gets here), and this run
/// is its window. A held lock and no answer stays [`DesktopError::AlreadyRunning`].
fn take_seat(state_dir: Option<&Path>, app: &AppConfig) -> Result<Seat, DesktopError> {
    match take_lock(state_dir) {
        Ok(guard) => Ok(Seat::Holds(guard)),
        Err(DesktopError::AlreadyRunning { .. }) if ControlClient::new(&app.socket).ping() => {
            Ok(Seat::WindowOnly)
        }
        Err(error) => Err(error),
    }
}

/// The product service of the run: its files under the data root, its catalog and socket the
/// daemon's own, and its log folder the app's (`AppConfig::log_dir`), so that "Open logs" shows the
/// job logs (`jobs/`) beside the daemon's and the shell's. The catalog it opens on is the file the daemon is started with
/// ([`AppConfig::catalog_path`], a relative `config` resolved the way the daemon resolves it); the
/// core points it at the catalog a daemon that answers names, and the service makes neither.
fn open_service(
    data_root: Option<&Path>,
    app: &AppConfig,
    control: &Path,
) -> Result<ProductService, DesktopError> {
    let mut paths = match data_root {
        Some(root) => ProductPaths::from_root(root.to_path_buf()),
        None => ProductPaths::default_for_user().map_err(|source| DesktopError::ProductFiles {
            root: PathBuf::from("(the user's data directory)"),
            source: DesktopError::cause(source),
        })?,
    };
    paths.catalog = app.catalog_path();
    paths.socket.clone_from(&app.socket);
    paths.logs.clone_from(&app.log_dir);
    ProductService::open_existing(paths, control.to_path_buf()).map_err(|source| {
        DesktopError::Product {
            source: DesktopError::cause(source),
        }
    })
}

/// The program the core starts as its daemon: the environment's `INFERENCE_BRAIN_CONTROL_BIN`, the
/// `ib` beside the running executable, or `ib` for the path to find. Never this executable: the
/// desktop binary is not a daemon, so a headless server never links a windowing toolkit (AD-1).
fn control_binary() -> PathBuf {
    control_binary_in(
        std::env::var_os(CONTROL_BIN_ENV).as_deref(),
        std::env::current_exe().ok().as_deref(),
    )
}

/// [`control_binary`] with the environment and the executable given: the resolver, testable
/// without a process environment (`docs/development/style.md`, rule 16).
fn control_binary_in(from_env: Option<&OsStr>, exe: Option<&Path>) -> PathBuf {
    if let Some(path) = from_env.filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    let name: &str = if cfg!(windows) { "ib.exe" } else { "ib" };
    if let Some(dir) = exe.and_then(Path::parent) {
        let sibling = dir.join(name);
        if sibling.is_file() {
            return sibling;
        }
    }
    PathBuf::from(name)
}

#[cfg(test)]
mod catalog_dir_tests {
    use super::*;
    use crate::testkit::TempDir;

    /// The installed app, started from a checkout that holds `inference-brain.models.toml`
    /// (as `cargo test` runs in one), took that catalog and skipped its setup. An installed copy
    /// looks for its catalog beside `app.toml` only; a build keeps the working directory.
    #[test]
    fn an_installed_copy_takes_no_catalog_from_the_directory_it_was_started_in() {
        let here = std::env::current_dir().expect("the working directory");
        assert!(
            here.join(config::CATALOG_FILE).is_file(),
            "the test runs in the checkout, whose catalog is the one the app must not take"
        );
        let temp = TempDir::new("catalog-dir");
        let app_config = temp.join("config/app.toml");
        let exe = Path::new("inference-brain");
        let installed = Tuning {
            origin: Some(Origin::Installed),
            ..Tuning::default()
        };
        let dir = catalog_working_dir(&installed, &app_config, exe);
        assert_eq!(dir, temp.join("config"));
        let app = AppConfig::default().with_product_catalog(&app_config, &dir);
        assert_eq!(app.config, temp.join("config").join(config::CATALOG_FILE));
        let build = Tuning {
            origin: Some(Origin::BuildFolder),
            ..Tuning::default()
        };
        assert_eq!(catalog_working_dir(&build, &app_config, exe), here);
    }

    /// The window and the tray work on the catalog `app.toml` names, below its `workdir`,
    /// whatever the directory they were started in holds and whatever their origin; the daemon is
    /// started on that same path (`catalog_path`).
    #[test]
    fn a_catalog_app_toml_names_is_the_one_of_every_origin() {
        let temp = TempDir::new("catalog-named");
        let app_config = temp.join("config/app.toml");
        std::fs::create_dir_all(temp.join("config")).expect("config directory");
        let work = temp.join("work");
        let text = format!(
            "config = \"models/own.toml\"\nworkdir = {:?}\n",
            work.display().to_string()
        );
        std::fs::write(&app_config, text).expect("app.toml");
        let started_in = temp.join("started-in");
        std::fs::create_dir_all(&started_in).expect("start directory");
        std::fs::write(started_in.join(config::CATALOG_FILE), "").expect("a stray catalog");
        let exe = Path::new("inference-brain");

        for origin in [Origin::Installed, Origin::BuildFolder] {
            let tuning = Tuning {
                origin: Some(origin),
                working_dir: Some(started_in.clone()),
                ..Tuning::default()
            };
            let dir = catalog_working_dir(&tuning, &app_config, exe);
            let app = AppConfig::load(&app_config)
                .expect("app.toml")
                .with_product_catalog(&app_config, &dir);
            assert_eq!(
                app.catalog_path(),
                work.join("models").join("own.toml"),
                "{origin:?}"
            );
        }
    }
}
