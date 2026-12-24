//! The daemon and the sinks the desktop tests share: an in-process Unix-socket responder that
//! answers the control routes and keeps every request it saw, a `Harness` whose `app.toml`, state
//! directory and product root all live in one `TempDir`, a bash fake daemon a test can have the
//! core spawn, and sinks that record what the core published.
//!
//! Every read in the fake carries its own deadline, so a test that stops it fails in seconds
//! instead of blocking. The fake is a Unix-socket server on a thread of the test process: it is
//! the daemon the desktop core talks to, never a model server.

use crate::app::autostart::Origin;
use crate::desktop::core::{DesktopCore, DesktopOptions};
use crate::desktop::dashboard::DashboardView;
use crate::desktop::error::DesktopError;
use crate::desktop::events::{ConnectionState, DesktopEvent, EventSink, Notice, WindowState};
use crate::desktop::poller::Paces;
use crate::desktop::start::Tuning;
use crate::desktop::token::SecretSink;
use crate::platform::ipc::{UnixListener, UnixStream};
use crate::platform::session::{Reading, TargetState};
use crate::product::ProductSnapshot;
use crate::sync::LockExt;
use crate::testkit::backend::write_fake_server;
use crate::testkit::{PATIENCE, TempDir, http_ok, wait_until};
use serde_json::json;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

/// A connection that sends nothing ends a blocked read this fast: a real request arrives in one
/// packet, so this is only the grace a wake-up connect needs.
const READ_GRACE: Duration = Duration::from_millis(200);
/// How long an accept waits before the loop looks at the stop flag again.
const ACCEPT_GRACE: Duration = Duration::from_millis(100);

/// The events a core published, in order.
#[derive(Default)]
pub(crate) struct RecordingSink {
    events: Mutex<Vec<DesktopEvent>>,
}

impl RecordingSink {
    pub(crate) fn shared() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub(crate) fn events(&self) -> Vec<DesktopEvent> {
        self.events.lock_recover().clone()
    }

    /// Every connection event, in order, repeats included: what the window was told, word for word.
    pub(crate) fn connection_events(&self) -> Vec<ConnectionState> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                DesktopEvent::Connection(state) => Some(state),
                _ => None,
            })
            .collect()
    }

    /// The connection states seen, in order, with a repeat collapsed to one.
    pub(crate) fn connections(&self) -> Vec<ConnectionState> {
        let mut states = Vec::new();
        for event in self.events() {
            if let DesktopEvent::Connection(state) = event
                && states.last() != Some(&state)
            {
                states.push(state);
            }
        }
        states
    }

    pub(crate) fn views(&self) -> Vec<DashboardView> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                DesktopEvent::Dashboard(view) => Some(DashboardView::clone(&view)),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn notices(&self) -> Vec<Notice> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                DesktopEvent::Notice(notice) => Some(notice),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn windows(&self) -> Vec<WindowState> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                DesktopEvent::Window(state) => Some(state),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn products(&self) -> Vec<ProductSnapshot> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                DesktopEvent::Product(snapshot) => Some(*snapshot),
                _ => None,
            })
            .collect()
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: DesktopEvent) {
        self.events.lock_recover().push(event);
    }
}

/// The clipboard behind `token_copy`: the one place a test may hold the value.
#[derive(Default)]
pub(crate) struct RecordingClipboard {
    writes: Mutex<Vec<String>>,
}

impl RecordingClipboard {
    pub(crate) fn writes(&self) -> Vec<String> {
        self.writes.lock_recover().clone()
    }
}

impl SecretSink for RecordingClipboard {
    fn write(&self, secret: &str) -> Result<(), DesktopError> {
        self.writes.lock_recover().push(secret.to_owned());
        Ok(())
    }
}

/// The lines a test run says: on standard error, which the test harness keeps with the test.
fn quiet(line: &str) {
    eprintln!("{line}");
}

/// One desktop run's files, every one of them inside a temporary directory.
pub(crate) struct Harness {
    pub(crate) dir: TempDir,
    pub(crate) app_config: PathBuf,
    pub(crate) state_dir: PathBuf,
    pub(crate) data_root: PathBuf,
    pub(crate) socket: PathBuf,
}

impl Harness {
    pub(crate) fn new(label: &str) -> Self {
        let dir = TempDir::new(label);
        std::fs::create_dir_all(dir.join("run")).expect("the run directory");
        let socket = dir.join("run/control.sock");
        let app_config = dir.write(
            "config/app.toml",
            format!(
                "config = \"{catalog}\"\nworkdir = \"{work}\"\nlog_dir = \"{log}\"\n\
                 last_model_file = \"{last}\"\nsocket = \"{socket}\"\nterminal = [\"true\"]\n\
                 autostart = true\n",
                catalog = dir.join("inference-brain.models.toml").display(),
                work = dir.path().display(),
                log = dir.join("logs").display(),
                last = dir.join("last-model").display(),
                socket = socket.display(),
            )
            .as_bytes(),
        );
        let harness = Self {
            state_dir: dir.join("state"),
            data_root: dir.join("data"),
            dir,
            app_config,
            socket,
        };
        // the catalog the daemon of this run loads; the core makes none, so the run has it. It holds
        // one model, as every catalog a daemon can load does (the core starts no daemon on one that
        // holds none): a fake engine program and a stub weights file stand behind the row, so that
        // the validation a catalog write makes passes.
        let program = harness.dir.join("engine/llama-server");
        write_fake_server(&program, "#!/bin/sh\nexit 0\n");
        let models = harness.data_root.join("models");
        std::fs::create_dir_all(&models).expect("the models directory");
        std::fs::write(models.join("harness.gguf"), b"GGUF").expect("a weights stub");
        harness.dir.write(
            "inference-brain.models.toml",
            format!(
                "[settings]\ndefault_model = \"harness-model\"\ndefault_preset = \"balanced\"\n\
                 default_port = 8081\nmodel_dir = \"{models}\"\nprompt_cache = false\n\n\
                 [backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"{program}\"\n\n\
                 [presets.balanced]\nargs = []\n\n\
                 [[models]]\nkey = \"harness-model\"\ndisplay_name = \"Harness model\"\n\
                 file = \"harness.gguf\"\nalias = \"default\"\npurpose = \"local-inference\"\nquant = \"unspecified\"\n\
                 kv = \"backend-default\"\nbackend = \"llama-cpp\"\nbackend_kind = \"llama-cpp\"\n\
                 backend_runtime = \"llama-cpp\"\nhint = \"\"\ncontext = 4096\nargs = []\n",
                models = models.display(),
                program = program.display(),
            )
            .as_bytes(),
        );
        harness
    }

    /// Rewrites the `config` of `app.toml` to `value`, written as the TOML string it is: a path
    /// below the run's directory, or a relative one.
    pub(crate) fn name_the_catalog(&self, value: &str) {
        let text = std::fs::read_to_string(&self.app_config).expect("app.toml");
        let old = self.catalog_path().display().to_string();
        assert!(text.contains(&old), "app.toml names the default catalog");
        std::fs::write(&self.app_config, text.replace(&old, value)).expect("rewrite app.toml");
    }

    /// Takes the catalog of the run away: a first run, or a path that was mistyped.
    pub(crate) fn remove_catalog(&self) {
        std::fs::remove_file(self.catalog_path()).expect("the catalog goes");
    }

    /// Options for a core that must not spawn: its control binary writes a marker when it runs.
    pub(crate) fn options(&self) -> DesktopOptions {
        DesktopOptions {
            app_config: Some(self.app_config.clone()),
            control_binary: Some(self.never_daemon()),
            ..DesktopOptions::default()
        }
    }

    /// The knobs of a test run: the lock, the product root and the paces, all of its own.
    pub(crate) fn tuning(&self, paces: Paces) -> Tuning {
        Tuning {
            state_dir: Some(self.state_dir.clone()),
            data_root: Some(self.data_root.clone()),
            autostart_dir: Some(self.autostart_dir()),
            // the program of a test is a build, which writes no entry: the entry is the subject
            origin: Some(Origin::Installed),
            working_dir: Some(self.dir.join("working-directory")),
            start_timeout: None,
            // the log of the shell is the process's own and is started once: a test says its lines here
            say: Some(quiet),
            // the session of a test is the usual one: the entry works
            session: Some(a_session_that_runs_entries),
            paces,
            // the tests that kill their daemon watch it stay gone; the revival names itself
            revive: false,
        }
    }

    /// The directory the run's "Start at login" entry goes to: its own, never the session's.
    pub(crate) fn autostart_dir(&self) -> PathBuf {
        self.dir.join("autostart")
    }

    /// Starts a core with the options of the test, at the documented paces.
    pub(crate) fn start(
        &self,
        options: DesktopOptions,
        sink: &Arc<RecordingSink>,
    ) -> Result<DesktopCore, DesktopError> {
        self.start_at(options, Paces::DOCUMENTED, sink)
    }

    /// [`Harness::start`] at the paces of the test.
    pub(crate) fn start_at(
        &self,
        options: DesktopOptions,
        paces: Paces,
        sink: &Arc<RecordingSink>,
    ) -> Result<DesktopCore, DesktopError> {
        DesktopCore::start_with(
            options,
            &self.tuning(paces),
            Arc::clone(sink) as Arc<dyn EventSink>,
        )
    }

    /// The same options with a control binary of the test's naming: the daemon the core spawns.
    pub(crate) fn spawning(&self, control: PathBuf) -> DesktopOptions {
        DesktopOptions {
            control_binary: Some(control),
            ..self.options()
        }
    }

    /// The catalog `app.toml` names: the one file the daemon of this run would load.
    pub(crate) fn catalog_path(&self) -> PathBuf {
        self.dir.join("inference-brain.models.toml")
    }

    /// `ui.toml` sits beside `app.toml`.
    pub(crate) fn prefs_path(&self) -> PathBuf {
        self.app_config
            .parent()
            .map_or(self.dir.join("ui.toml"), |parent| parent.join("ui.toml"))
    }

    /// A program that must never run: its marker would say that it did.
    pub(crate) fn never_daemon(&self) -> PathBuf {
        let marker = self.spawn_marker().display().to_string();
        self.script(
            "never-daemon.sh",
            &format!("touch '{marker}'\nexec sleep 30\n"),
        )
    }

    /// A bash daemon for the core to spawn: it writes its pid and the spawn marker, then exits
    /// when the shutdown marker appears. `stubborn` ignores `TERM` and the marker, as a daemon
    /// stuck in a stop does. It answers nothing itself: the test's fake socket speaks for it.
    pub(crate) fn spawned_daemon(&self, stubborn: bool) -> PathBuf {
        let pid = self.daemon_pid_file().display().to_string();
        let ran = self.spawn_marker().display().to_string();
        let body = if stubborn {
            format!("echo $$ > '{pid}'\ntouch '{ran}'\ntrap '' TERM INT\nexec sleep 30\n")
        } else {
            format!(
                "echo $$ > '{pid}'\ntouch '{ran}'\nwhile [ ! -f '{marker}' ]; do sleep 0.05; done\n",
                marker = self.shutdown_marker().display()
            )
        };
        self.script("spawned-daemon.sh", &format!("#!/usr/bin/env bash\n{body}"))
    }

    /// Writes an executable bash script in the run's directory.
    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.dir.join(name);
        write_fake_server(&path, body);
        path
    }

    pub(crate) fn spawn_marker(&self) -> PathBuf {
        self.dir.join("daemon-spawned")
    }

    pub(crate) fn daemon_spawned(&self) -> bool {
        self.spawn_marker().exists()
    }

    pub(crate) fn daemon_pid_file(&self) -> PathBuf {
        self.dir.join("daemon.pid")
    }

    pub(crate) fn shutdown_marker(&self) -> PathBuf {
        self.dir.join("shutdown-requested")
    }

    pub(crate) fn daemon_pid(&self) -> u32 {
        std::fs::read_to_string(self.daemon_pid_file())
            .unwrap_or_default()
            .trim()
            .parse()
            .unwrap_or(0)
    }
}

/// The session of the usual test: systemd has started the autostart target, so the entry works.
pub(crate) fn a_session_that_runs_entries() -> Reading {
    Reading {
        target: TargetState::Active,
        desktop: None,
        hyprland_lua: false,
    }
}

/// Paces fast enough for a test to watch a dozen polls in a fraction of a second.
pub(crate) fn quick_paces() -> Paces {
    Paces {
        live: Duration::from_millis(20),
        normal: Duration::from_millis(20),
        aside: Duration::from_millis(20),
        hidden: Duration::from_millis(100),
    }
}

/// Paces so slow that the poller makes the one poll of its start and no other: a test that needs
/// the core to learn something at a door, and not from a poll, uses these.
pub(crate) fn still_paces() -> Paces {
    let hour = Duration::from_secs(3600);
    Paces {
        live: hour,
        normal: hour,
        aside: hour,
        hidden: hour,
    }
}

/// What the fake answers, and what a shutdown request does to it.
#[derive(Clone, Debug)]
pub(crate) struct Answers {
    /// The dashboard body of each successive poll; the last one repeats.
    pub(crate) dashboards: Vec<String>,
    /// A reply for the dashboard, byte for byte, replacing the bodies above.
    pub(crate) dashboard_raw: Option<Vec<u8>>,
    /// The body of `GET /status`, which is also the ping.
    pub(crate) status: String,
    pub(crate) gateway: String,
    /// A reply for `GET /gateway`, byte for byte, replacing the body above.
    pub(crate) gateway_raw: Option<Vec<u8>>,
    /// The body of `GET /gateway/usage`: the day the port counted.
    pub(crate) role_usage: String,
    /// A reply for `GET /gateway/usage`, byte for byte: the 404 of a daemon without the route.
    pub(crate) role_usage_raw: Option<Vec<u8>>,
    pub(crate) history: String,
    /// The body of `GET /energy/history`: the ledger's range.
    pub(crate) energy_history: String,
    /// A reply for `GET /energy/history`, byte for byte: the 404 of a daemon without the route.
    pub(crate) energy_history_raw: Option<Vec<u8>>,
    /// A reply for `POST /energy/tariff`, byte for byte, replacing the 200 below.
    pub(crate) tariff_raw: Option<Vec<u8>>,
    /// Write this file when a shutdown is asked for: the marker a spawned fake daemon watches.
    pub(crate) shutdown_marker: Option<PathBuf>,
    /// Stop serving, socket file and all, after a shutdown: the attached daemon has gone.
    pub(crate) shutdown_closes: bool,
    /// Take two seconds to answer a shutdown, as a daemon stopping a model does.
    pub(crate) shutdown_slowly: bool,
    /// Hold every dashboard poll at this gate until the test opens it: a daemon that is busy, and
    /// a poll that blocks in its read.
    pub(crate) dashboard_gate: Option<Gate>,
    /// Hold every `POST` but the shutdown at this gate until the test opens it: a job of the window
    /// that is still running because the daemon has not answered its request.
    pub(crate) post_gate: Option<Gate>,
}

/// A door the fake holds the dashboard polls at, closed until the test opens it. The test sees
/// that a poll has reached it, so it acts while that poll is blocked, and not after a guess.
#[derive(Clone, Debug)]
pub(crate) struct Gate(Arc<GateState>);

#[derive(Debug)]
struct GateState {
    /// Dropped to open the gate: every wait on `held` then ends at once.
    closed: Mutex<Option<mpsc::Sender<()>>>,
    held: Mutex<mpsc::Receiver<()>>,
    entered: AtomicUsize,
}

impl Gate {
    pub(crate) fn closed() -> Self {
        let (closed, held) = mpsc::channel();
        Self(Arc::new(GateState {
            closed: Mutex::new(Some(closed)),
            held: Mutex::new(held),
            entered: AtomicUsize::new(0),
        }))
    }

    /// How many polls have reached the gate.
    pub(crate) fn entered(&self) -> usize {
        self.0.entered.load(Ordering::SeqCst)
    }

    /// Lets every poll through, those held and those to come.
    pub(crate) fn open(&self) {
        drop(self.0.closed.lock_recover().take());
    }

    /// The fake's side: hold the poll here. A gate nobody opens lets go at the patience of a test.
    fn hold(&self) {
        self.0.entered.fetch_add(1, Ordering::SeqCst);
        // the answer does not matter: the sender is dropped to open the gate, or the patience ends
        let _ = self.0.held.lock_recover().recv_timeout(PATIENCE);
    }
}

impl Default for Answers {
    fn default() -> Self {
        Self {
            dashboards: vec![dashboard_document("full")],
            dashboard_raw: None,
            status: STATUS_RUNNING.to_owned(),
            gateway: GATEWAY_TOKEN.to_owned(),
            gateway_raw: None,
            role_usage: GATEWAY_IDLE.to_owned(),
            role_usage_raw: None,
            history: HISTORY_EMPTY.to_owned(),
            energy_history: "{}".to_owned(),
            energy_history_raw: None,
            tariff_raw: None,
            shutdown_marker: None,
            shutdown_closes: false,
            shutdown_slowly: false,
            dashboard_gate: None,
            post_gate: None,
        }
    }
}

impl Answers {
    /// A daemon that is up and answers; it goes when it is asked, and its socket says so.
    pub(crate) fn up() -> Self {
        Self::default()
    }

    /// A daemon that names `catalog` as the one it runs, in `GET /status` and in the status the
    /// dashboard carries, which is the one the poller reads.
    pub(crate) fn naming(catalog: &Path) -> Self {
        Self::with_status(status_naming_catalog(catalog))
    }

    /// [`Answers::naming`] with the user catalog it layers over that catalog.
    pub(crate) fn naming_both(catalog: &Path, user_catalog: &Path) -> Self {
        Self::with_status(status_naming_both(catalog, user_catalog))
    }

    /// A daemon whose `/status` and dashboard status are `status`.
    pub(crate) fn with_status(status: String) -> Self {
        Self {
            dashboards: vec![dashboard_with(&status, "full")],
            status,
            ..Self::up()
        }
    }
}

/// The status the fake answers by default: a model that is up, idle, with no switch running.
const STATUS_RUNNING: &str =
    r#"{"state":"running","model":"first-model","request_telemetry":{"gateway":{"in_flight":0}}}"#;
const GATEWAY_TOKEN: &str =
    r#"{"listening":true,"address":"127.0.0.1","port":18080,"auth":"token","lan_exposed":false}"#;
/// A port that has counted nothing today: the document of a daemon whose public port routed no
/// request of this day.
const GATEWAY_IDLE: &str = r#"{"requests":{},"requests_total":{},"switches":{"today":0,"since_start":0,"last":null,"refused":0,"refused_since_start":0}}"#;
const HISTORY_EMPTY: &str = r#"{"interval_ms":5000,"generation":null,"samples":[]}"#;

/// The status of a daemon that **names the catalog it runs on**: `configuration` carries
/// `catalog_path`, absolute as the daemon resolved it. The desktop core reads that path to point
/// its catalog edits at the file of the daemon on the socket, so a test chooses the file by
/// naming it here. [`status_naming_nothing`] is the other half: an older daemon.
pub(crate) fn status_naming_catalog(catalog: &Path) -> String {
    status_with_paths(Some(&catalog.display().to_string()), None)
}

/// [`status_naming_catalog`] that also names the user catalog the daemon layers over its catalog.
pub(crate) fn status_naming_both(catalog: &Path, user_catalog: &Path) -> String {
    status_with_paths(
        Some(&catalog.display().to_string()),
        Some(&user_catalog.display().to_string()),
    )
}

/// A status whose `configuration` carries the paths exactly as given, relative ones and `null`
/// included: what a test says the daemon wrote is what the core reads.
pub(crate) fn status_with_paths(catalog: Option<&str>, user_catalog: Option<&str>) -> String {
    serde_json::to_string(&json!({
        "state": "running",
        "model": "first-model",
        "configuration": {
            "generation": 1,
            "last_error": null,
            "pending": false,
            "catalog_path": catalog,
            "local_config_path": null,
            "user_catalog_path": user_catalog
        },
        "request_telemetry": {"gateway": {"in_flight": 0}}
    }))
    .expect("a status the fake writes")
}

/// The status of a daemon that names **no** catalog: no `configuration` object at all, as the
/// `/status` of a daemon too old to name its catalog answers. A tolerant reader takes every key of that
/// object as absent, which is what a client sees: no path.
pub(crate) fn status_naming_nothing() -> String {
    STATUS_RUNNING.to_owned()
}

/// The status of a model being switched in: the state a quit must not wait behind.
pub(crate) fn status_switching() -> String {
    r#"{"state":"loading","model":"second-model","startup":{"state":"weights","progress":30},"transition":{"generation":7,"phase":"switching","requested_model":"second-model","active_model":"first-model","error":null,"state":"running","action":"switch"},"request_telemetry":{"gateway":{"in_flight":1}}}"#.to_owned()
}

/// The fake daemon: a Unix socket that answers the control routes and keeps every request.
pub(crate) struct FakeDaemon {
    server: Arc<Server>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// The state behind the fake's thread: the requests it saw, its answer script, its counters.
struct Server {
    socket: PathBuf,
    requests: Mutex<Vec<String>>,
    answers: Mutex<Answers>,
    polls: AtomicUsize,
    stop: AtomicBool,
}

impl FakeDaemon {
    /// Binds `harness.socket` and answers `answers`; bound before this returns.
    pub(crate) fn serving(harness: &Harness, answers: Answers) -> Self {
        Self::at(&harness.socket, answers)
    }

    /// Binds a socket of the caller's naming.
    pub(crate) fn at(socket: &Path, answers: Answers) -> Self {
        let server = Arc::new(Server {
            socket: socket.to_path_buf(),
            requests: Mutex::new(Vec::new()),
            answers: Mutex::new(answers),
            polls: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
        });
        let thread = server.serve();
        Self {
            server,
            thread: Mutex::new(Some(thread)),
        }
    }

    /// Binds once `marker` exists, and hands the running fake to the caller: a core that spawns
    /// its daemon answers only after that spawn, so the socket has to wait for the marker. The
    /// fake lives on this thread until `stop` is sent, which is what keeps a spawned daemon's
    /// socket serving for the whole test.
    pub(crate) fn serving_when(
        marker: PathBuf,
        socket: PathBuf,
        answers: Answers,
    ) -> (JoinHandle<()>, mpsc::Sender<()>) {
        let (done_tx, done_rx) = mpsc::channel();
        let (up_tx, up_rx) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let watched = marker;
            wait_until("the spawned daemon to be up", PATIENCE, move || {
                watched.exists()
            });
            let fake = Self::at(&socket, answers);
            let _ = up_tx.send(());
            // The fake serves until the test says stop; dropping it takes the socket away.
            let _ = done_rx.recv_timeout(PATIENCE);
            drop(fake);
        });
        up_rx
            .recv_timeout(PATIENCE)
            .expect("the fake socket is bound once the daemon is up");
        (thread, done_tx)
    }

    pub(crate) fn set_answers(&self, answers: Answers) {
        *self.server.answers.lock_recover() = answers;
    }

    pub(crate) fn answers(&self) -> Answers {
        self.server.answers.lock_recover().clone()
    }

    /// Every request head the fake saw, one entry per request.
    pub(crate) fn requests(&self) -> Vec<String> {
        self.server.requests.lock_recover().clone()
    }

    pub(crate) fn saw(&self, needle: &str) -> bool {
        self.server
            .requests
            .lock_recover()
            .iter()
            .any(|request| request.contains(needle))
    }

    /// How many dashboard polls the fake answered.
    pub(crate) fn polls(&self) -> usize {
        self.server.polls.load(Ordering::SeqCst)
    }

    /// Waits until the fake has answered `count` dashboard polls.
    pub(crate) fn wait_for_polls(&self, count: usize) {
        let polls = &self.server.polls;
        wait_until("the fake daemon to answer the polls", PATIENCE, move || {
            polls.load(Ordering::SeqCst) >= count
        });
    }

    /// Stops serving and removes the socket file, so the next connect fails at once.
    pub(crate) fn go_offline(&self) {
        self.server.stop.store(true, Ordering::SeqCst);
        self.server.wake();
        let thread = self.thread.lock_recover().take();
        if let Some(thread) = thread {
            thread
                .join()
                .expect("the fake daemon's thread ends cleanly");
        }
        let _ = std::fs::remove_file(&self.server.socket); // best effort: it may already be gone
    }

    /// Serves again, keeping the requests and the answer script.
    pub(crate) fn come_online(&self) {
        self.server.stop.store(false, Ordering::SeqCst);
        let thread = self.server.serve();
        *self.thread.lock_recover() = Some(thread);
    }
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        self.server.stop.store(true, Ordering::SeqCst);
        self.server.wake();
        let thread = self.thread.lock_recover().take();
        if let Some(thread) = thread {
            thread
                .join()
                .expect("the fake daemon's thread ends cleanly");
        }
    }
}

impl Server {
    /// Binds the socket, replacing a stale file, and starts the thread that serves it.
    fn serve(self: &Arc<Self>) -> JoinHandle<()> {
        if self.socket.exists() {
            std::fs::remove_file(&self.socket).expect("replace a stale socket");
        }
        let listener =
            Arc::new(UnixListener::bind(&self.socket).expect("bind the fake daemon's socket"));
        let server = Arc::clone(self);
        std::thread::spawn(move || server.accept_loop(&listener))
    }

    /// The accept loop, on a non-blocking listener: the stop flag is seen within the grace, a
    /// socket that was removed (the daemon went away) ends the loop by itself, and a connect that
    /// sends nothing is dropped at the read deadline.
    fn accept_loop(&self, listener: &UnixListener) {
        listener
            .set_nonblocking(true)
            .expect("a non-blocking fake daemon");
        loop {
            if self.stop.load(Ordering::SeqCst) {
                return;
            }
            match listener.accept() {
                Ok((stream, _)) => self.answer(stream),
                Err(source) if source.kind() == io::ErrorKind::WouldBlock => {
                    // negative assertion: bounded observation window (the grace of a poll for work)
                    std::thread::sleep(ACCEPT_GRACE);
                }
                Err(_) => return,
            }
        }
    }

    fn wake(&self) {
        if let Ok(stream) = UnixStream::connect(&self.socket) {
            drop(stream); // best effort: the connect is the whole point
        }
    }

    /// One connection: read the request, record it, answer it.
    fn answer(&self, mut stream: UnixStream) {
        stream
            .set_read_timeout(Some(READ_GRACE))
            .expect("a read deadline on the fake's connection");
        let Some(request) = read_request(&mut stream) else {
            return;
        };
        let head = request.lines().next().unwrap_or_default().to_string();
        self.requests.lock_recover().push(request);
        let script = self.answers.lock_recover().clone();
        let Some((method, path)) = split(&head) else {
            return;
        };
        if method == "POST" && path == "/shutdown" {
            self.shutdown(&script);
            let _ = stream.write_all(&http_ok("{}"));
            return;
        }
        if method == "POST"
            && let Some(gate) = &script.post_gate
        {
            gate.hold();
        }
        let reply = self.reply(&script, path);
        let _ = stream.write_all(&reply);
    }

    /// A shutdown request: the marker a spawned fake daemon watches, and the end of the daemon
    /// when its script says it goes.
    fn shutdown(&self, script: &Answers) {
        if script.shutdown_slowly {
            // negative assertion: bounded observation window (a shutdown that is slow to answer)
            std::thread::sleep(Duration::from_secs(2));
        }
        if let Some(marker) = &script.shutdown_marker {
            std::fs::write(marker, b"shutdown\n").expect("write the shutdown marker");
        }
        if script.shutdown_closes {
            self.stop.store(true, Ordering::SeqCst);
            let _ = std::fs::remove_file(&self.socket); // best effort: the exit is what quit waits for
        }
    }

    /// The body of one route: the dashboard polls step through the script, the rest repeat.
    fn reply(&self, script: &Answers, path: &str) -> Vec<u8> {
        if path.starts_with("/dashboard") {
            if let Some(gate) = &script.dashboard_gate {
                gate.hold();
            }
            let index = usize::min(
                self.polls.fetch_add(1, Ordering::SeqCst),
                script.dashboards.len().saturating_sub(1),
            );
            return match &script.dashboard_raw {
                Some(raw) => raw.clone(),
                None => http_ok(&script.dashboards[index]),
            };
        }
        // The usage route is its own answer, and it is read **before** the `/gateway` prefix.
        if path.starts_with("/gateway/usage") {
            return match &script.role_usage_raw {
                Some(raw) => raw.clone(),
                None => http_ok(&script.role_usage),
            };
        }
        if path.starts_with("/gateway") {
            return match &script.gateway_raw {
                Some(raw) => raw.clone(),
                None => http_ok(&script.gateway),
            };
        }
        if path.starts_with("/telemetry/history") {
            return http_ok(&script.history);
        }
        // The per-request list, in the shape `request_history` is served in: one request of a
        // launch, newest first, the engine's own prompt-read time beside its decode speed.
        if path.starts_with("/telemetry/requests") {
            return http_ok(
                r#"{"generation":1,"kept":1,"requests":[{"ended_ms":1700000000001,"prompt_tokens":320000,"cached_tokens":319840,"output_tokens":300,"ttft_ms":35,"prompt_ms":30.4,"decode_tps":175.2,"duration_ms":1735,"approximate":false}]}"#,
            );
        }
        if path.starts_with("/energy/history") {
            return match &script.energy_history_raw {
                Some(raw) => raw.clone(),
                None => http_ok(&script.energy_history),
            };
        }
        if path.starts_with("/energy/tariff") {
            return match &script.tariff_raw {
                Some(raw) => raw.clone(),
                None => http_ok(r#"{"currency":"EUR","steps":[],"applied":true}"#),
            };
        }
        http_ok(&script.status)
    }
}

/// The request as text: the head up to the blank line and the `Content-Length` body. `None` when
/// the peer sends nothing before its deadline.
fn read_request(stream: &mut UnixStream) -> Option<String> {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4096];
    let head_end;
    loop {
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            return (!bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned());
        }
        bytes.extend_from_slice(&buffer[..read]);
        if let Some(end) = find_head_end(&bytes) {
            head_end = end;
            break;
        }
    }
    let want = head_end + content_length(&bytes[..head_end]);
    while bytes.len() < want {
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            return None;
        }
        bytes.extend_from_slice(&buffer[..read]);
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn find_head_end(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|position| position + 4)
}

fn content_length(head: &[u8]) -> usize {
    String::from_utf8_lossy(head)
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length:"))
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(0)
}

fn split(line: &str) -> Option<(&str, &str)> {
    let mut words = line.split_whitespace();
    Some((words.next()?, words.next()?))
}

/// A reply with a chosen status, for a fake that refuses.
pub(crate) fn http_reply(status: u16, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status} Refused\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// One dashboard document as the daemon writes it: the components, the revision, the marker.
pub(crate) fn dashboard_document(kind: &str) -> String {
    dashboard_with(STATUS_RUNNING, kind)
}

/// The dashboard of a given status and model component, as one poll answers it.
pub(crate) fn dashboard_with(status: &str, kind: &str) -> String {
    let models = if kind == "unchanged" {
        r#"{"unchanged":true}"#
    } else {
        r#"{"models":[{"key":"first-model","display_name":"First","available":true}],"roles":{},"default_model":"first-model"}"#
    };
    format!(
        "{{\"status\":{status},\"models\":{models},\"models_revision\":7,\
         \"runtime\":{{\"primary\":{{\"state\":\"running\"}},\"approval\":{{\"state\":\"stopped\"}},\"slots\":[]}},\
         \"events\":{{\"events\":[]}},\"telemetry\":{{\"available\":false}},\
         \"gpu\":{{\"available\":false}},\"host\":{{}},\"context_probe\":{{\"active\":null}},\
         \"generation\":3,\"revision\":12,\"sampled_at_ms\":1700000000000,\
         \"requests\":{{\"requests\":[]}}}}"
    )
}

/// The same document with a request in flight on the public port.
pub(crate) fn dashboard_document_live() -> String {
    dashboard_document("full").replace(
        r#""request_telemetry":{"gateway":{"in_flight":0}}"#,
        r#""request_telemetry":{"gateway":{"in_flight":2}}"#,
    )
}
