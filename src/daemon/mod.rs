//! The daemon: the control-socket server, its connection handlers, the performance sampler and
//! (started here, in `control_plane::energy`) the energy sampler.
//!
//! [`run`] is `ib daemon`; [`run_daemon`] is the same loop for a caller that owns the thread
//! (the one-shot terminal UI session).

use crate::backends::builds::{EngineBuilds, SystemProbeHost};
use crate::config::Config;
use crate::context_probe::ContextProbeManager;
use crate::control_plane;
use crate::control_protocol::context::ConnectionContext;
use crate::daemon_launch::last_words::{LastWords, Scrub};
use crate::gpu::GpuCollector;
use crate::last_model::initial_launch_request;
use crate::launch::LaunchRequest;
use crate::platform::ipc::{UnixListener, check_socket_path};
use crate::platform::signals;
use crate::platform::stdio::{error_line, out_line, release_stderr};
use crate::supervisor::{StopFailure, Supervisor, spawn_exit_watchdog_until};
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventSeverity, RequestHistory};
use crate::{hibernation_policy, inference_gateway};
use connections::{
    ConnectionTask, MAX_CONNECTION_TASKS, disconnect_and_join_connection_tasks,
    reap_finished_connection_tasks, reject_connection_at_capacity,
};
use error::{BindError, DaemonError, ServeFailure, StopFailures};
use idle_turn::IdleTurn;
use listener::prepare_daemon_listener;
use lock::DaemonLock;
use options::{DaemonOptions, daemon_options};
use sampler::spawn_performance_collector;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub(crate) mod connection;
pub(crate) mod connections;
pub(crate) mod error;
pub(crate) mod gateway_token;
#[cfg(all(test, unix))]
mod gateway_token_tests;
mod http;
mod idle_turn;
mod listener;
mod lock;
pub(crate) mod options;
mod resume;
mod sampler;
#[cfg(all(test, unix))]
pub(crate) mod tests;

/// `ib daemon`: parse the daemon options, install the shutdown handlers and serve until asked
/// to stop. A daemon whose standard error is released (`--release-stderr`: an app started it)
/// leaves its last words in the log folder when it ends on an error, with the lines of its
/// error taken through `scrub` ([`crate::daemon_launch::last_words`]).
pub(crate) fn run(
    config: Config,
    config_path: PathBuf,
    mut args: Vec<String>,
    scrub: Scrub,
) -> Result<(), DaemonError> {
    let options = daemon_options(&mut args, config_path)?;
    signals::install_shutdown_handlers()?;
    let last_words = last_words_of(&options, scrub);
    run_daemon_with(
        config,
        options,
        &Arc::new(AtomicBool::new(false)),
        last_words.as_ref(),
    )
}

/// The writer of the last words of a daemon that has given up its standard error, if it has a log
/// folder to leave them in.
fn last_words_of(options: &DaemonOptions, scrub: Scrub) -> Option<LastWords> {
    let log_dir = options
        .log_dir
        .as_deref()
        .filter(|_| options.release_stderr)?;
    Some(LastWords::in_dir(log_dir, scrub))
}

/// Gives the supervisor the engine builds the daemon reads rules into, run as owned children of
/// this process. Done once, before the control plane starts and takes the same `Arc` from it.
fn install_engine_builds(supervisor: &Mutex<Supervisor>) {
    supervisor
        .lock_recover()
        .set_engine_builds(Arc::new(EngineBuilds::probing(Arc::new(SystemProbeHost))));
}

/// Serves the control socket until `shutdown_requested` is set or a shutdown signal arrives,
/// then stops the supervisor and its children. It leaves no last words.
pub(crate) fn run_daemon(
    config: Config,
    options: DaemonOptions,
    shutdown_requested: &Arc<AtomicBool>,
) -> Result<(), DaemonError> {
    run_daemon_with(config, options, shutdown_requested, None)
}

/// [`run_daemon`] that, given `last_words`, writes the error it ends on once it has served (an
/// error before that is a start failure, which the owner reads from the standard error it still
/// holds), and a panic on the main thread.
pub(crate) fn run_daemon_with(
    config: Config,
    options: DaemonOptions,
    shutdown_requested: &Arc<AtomicBool>,
    last_words: Option<&LastWords>,
) -> Result<(), DaemonError> {
    let first = Initial::of(&config, &options);
    let (_daemon_lock, listener) = bind_control_socket(&options.socket)?;
    let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output_and_log_dir(
        config,
        options.last_model_file.clone(),
        options.terminal_output,
        options.log_dir.clone(),
    )));
    install_engine_builds(&supervisor);
    configure_gateway(&supervisor, &options.socket)?;
    let pending = start_first(&mut supervisor.lock_recover(), &options, first);
    let watchdog = spawn_exit_watchdog_until(
        Arc::clone(&supervisor),
        Duration::from_secs(1),
        Arc::clone(shutdown_requested),
    );
    let performance_collector = spawn_performance_collector(
        Arc::clone(&supervisor),
        Arc::clone(shutdown_requested),
        Duration::from_secs(2),
    );
    if options.terminal_output {
        out_line!("ib listening on {}", options.socket.display());
    }
    let context = Arc::new(connection_context(
        &supervisor,
        &options,
        shutdown_requested,
    ));
    // Joined at stop, after the shutdown flag is set; the daemon flushes the ledger after it.
    let energy_sampler = control_plane::energy::spawn_sampler(
        &context.control,
        Arc::clone(&context.gpu),
        Arc::clone(shutdown_requested),
    );
    begin_serving(&options, last_words);
    // The listener is bound and the control plane is up: the load of the remembered model, which
    // can take longer than the shell waits for a first answer, starts now and never holds the
    // daemon back.
    let resume = pending.and_then(|pending| resume::spawn(pending, &context));
    let (tasks, serving) = serve_connections(
        &listener,
        &context,
        shutdown_requested,
        IdleTurn::new(ACCEPT_IDLE_WAIT),
    );
    drop(listener);
    shutdown_requested.store(true, Ordering::SeqCst);
    let outcome = Running {
        supervisor,
        context,
        watchdog,
        performance_collector,
        energy_sampler,
        resume,
        tasks,
        socket: options.socket,
    }
    .stop(serving);
    leave_last_words(last_words, &outcome);
    outcome
}

/// The daemon serves from here on: its last words, if it leaves any, are armed first (the file
/// of an earlier run goes, and a failure of the arm still reaches the owner's copy of the
/// stream), and only then its standard error is given up when the option says so.
fn begin_serving(options: &DaemonOptions, last_words: Option<&LastWords>) {
    if let Some(words) = last_words {
        words.arm();
    }
    if options.release_stderr {
        release_start_stderr();
    }
}

/// The daemon's run is over: an error it ends on is its last words; a clean stop leaves none.
fn leave_last_words(last_words: Option<&LastWords>, outcome: &Result<(), DaemonError>) {
    let Some(words) = last_words else {
        return;
    };
    if let Err(error) = outcome {
        words.record(error);
    }
    words.disarm();
}

/// Points standard error at the null device: the daemon serves, so the app that started it has what
/// it needs of the stream (why a start failed), and nothing the daemon does from here on may wait
/// for it, or panic when it is gone. A failure is said on the stream that is left.
fn release_start_stderr() {
    if let Err(error) = release_stderr() {
        error_line!("[inference-brain] could not release standard error: {error}");
    }
}

/// Takes the daemon lock and binds the control socket, which is polled rather than waited on.
fn bind_control_socket(socket: &Path) -> Result<(DaemonLock, UnixListener), DaemonError> {
    // before a directory or a lock is made for it: a path that cannot be bound is told in words
    // that name the limit, not by the bind that fails on it
    check_socket_path(socket).map_err(BindError::from)?;
    let (lock, listener) = prepare_daemon_listener(socket)?;
    listener
        .set_nonblocking(true)
        .map_err(|source| DaemonError::SetNonblocking {
            path: socket.to_path_buf(),
            source,
        })?;
    Ok((lock, listener))
}

/// What every connection handler shares: the control plane, the supervisor and the services a
/// request reads.
fn connection_context(
    supervisor: &Arc<Mutex<Supervisor>>,
    options: &DaemonOptions,
    shutdown_requested: &Arc<AtomicBool>,
) -> ConnectionContext {
    let gpu = Arc::new(GpuCollector::new());
    let context_probe = Arc::new(ContextProbeManager::new(probe_dir(
        options.log_dir.as_deref(),
        &options.socket,
    )));
    let control = control_plane::ControlPlane::start(
        Arc::clone(supervisor),
        Arc::clone(&gpu),
        Arc::clone(&context_probe),
        options.config_path.clone(),
        Arc::clone(shutdown_requested),
    );
    ConnectionContext {
        control,
        supervisor: Arc::clone(supervisor),
        request_history: Arc::new(Mutex::new(RequestHistory::new(200))),
        gpu,
        context_probe,
        config_path: options.config_path.clone(),
        last_model_file: options.last_model_file.clone(),
        shutdown_requested: Some(Arc::clone(shutdown_requested)),
        terminal_output: options.terminal_output,
    }
}

/// Starts the gateway in front of the supervisor's backends: the hibernation policy it admits
/// requests by, and the listeners for the models' public ports.
fn configure_gateway(
    supervisor: &Arc<Mutex<Supervisor>>,
    socket: &Path,
) -> Result<(), DaemonError> {
    // Unit daemons use their private socket fixture, never host preferences.
    let policy_path = if cfg!(test) {
        socket.with_extension("hibernation-test.json")
    } else {
        hibernation_policy::default_policy_path()
    };
    let events = supervisor.lock_recover().event_log();
    if !cfg!(test) {
        adopt_legacy_policy(&policy_path, &events);
    }
    let policy = hibernation_policy::HibernationPolicy::load(&policy_path)?;
    let admission = supervisor.lock_recover().sleep.admission();
    // The gateway keys of the catalog, read in one leaf statement; the keyring is not touched
    // under the lifecycle lock (rule 2): the token is prepared after this guard is released.
    let (
        max_body_mib,
        switch_dwell_secs,
        switch_max_per_minute,
        switch_deadline_secs,
        gateway_auth,
        gateway_routing,
        allowed_hosts,
    ) = {
        let supervisor = supervisor.lock_recover();
        (
            supervisor.gateway_max_body_mib(),
            supervisor.gateway_switch_dwell_secs(),
            supervisor.gateway_switch_max_per_minute(),
            supervisor.gateway_switch_deadline_secs(),
            supervisor.gateway_auth(),
            supervisor.gateway_routing(),
            supervisor.gateway_allowed_hosts(),
        )
    };
    let auth = gateway_token::prepare(gateway_auth, allowed_hosts, &events)?;
    let catalog = inference_gateway::GatewayCatalog {
        max_body_mib,
        switch_dwell_secs,
        switch_max_per_minute,
        switch_deadline_secs,
        routing: gateway_routing,
        auth,
    };
    let gateway =
        inference_gateway::GatewayPorts::with_catalog(supervisor, events, admission, &catalog)?;
    supervisor
        .lock_recover()
        .configure_gateway(gateway, &policy, policy_path)
        .map_err(DaemonError::ConfigureGateway)
}

/// The default policy file of an earlier build, moved beside `app.toml` once when no file is there
/// yet. A file the environment names (`INFERENCE_BRAIN_HIBERNATION_FILE`) is its own and
/// is never replaced by an old default. The move, or why it failed, is one event.
fn adopt_legacy_policy(policy_path: &Path, events: &Arc<Mutex<crate::telemetry::EventLog>>) {
    if std::env::var_os("INFERENCE_BRAIN_HIBERNATION_FILE").is_some_and(|path| !path.is_empty()) {
        return;
    }
    let Some(legacy) = hibernation_policy::legacy_policy_path() else {
        return;
    };
    let (severity, message) = match hibernation_policy::adopt_legacy(policy_path, &legacy) {
        Ok(None) => return,
        Ok(Some(from)) => (
            EventSeverity::Info,
            format!(
                "hibernation preferences moved from {} to {}",
                from.display(),
                policy_path.display()
            ),
        ),
        Err(error) => (
            EventSeverity::Warn,
            format!("the earlier hibernation preferences were not moved: {error}"),
        ),
    };
    events.lock_recover().record(crate::telemetry::EventRecord {
        kind: EventKind::HibernationPolicyMoved,
        severity,
        message,
        model: None,
        pid: None,
        duration_ms: None,
        preflight_facts: None,
    });
}

/// Where context probes write their results: below the log directory, else next to the socket.
fn probe_dir(log_dir: Option<&Path>, socket: &Path) -> PathBuf {
    log_dir
        .map(|path| path.join("context-probes"))
        .unwrap_or_else(|| {
            socket
                .parent()
                .unwrap_or(Path::new("/tmp"))
                .join("context-probes")
        })
}

/// What the daemon starts with: the launch request it would make, why, and whether an idle daemon
/// makes it once it serves (`[settings].load_last_model`).
struct Initial {
    request: LaunchRequest,
    event: EventKind,
    resumes: bool,
    /// An ownership-checked unload leaves an idle daemon's endpoint stopped.
    held: bool,
}

impl Initial {
    /// What `config` and the last-model file of `options` say the daemon starts with. An idle
    /// daemon resumes only a remembered model the owner did not unload on purpose.
    fn of(config: &Config, options: &DaemonOptions) -> Self {
        let last_model_file = options.last_model_file.as_deref();
        let (request, event) = initial_launch_request(config, last_model_file);
        Self {
            request,
            event,
            resumes: resume::resumes(options.idle, config, event, last_model_file),
            held: last_model_file.is_some_and(crate::last_model::is_held),
        }
    }
}

/// The first thing a daemon does before it serves: an idle one waits; one that is not idle loads
/// the model the last run served, or the default one. An idle daemon that resumes the remembered
/// model waits too, and hands back the start to make once it serves (see `resume`): a load can
/// take longer than the shell waits for the daemon's first answer. An idle daemon that resumes
/// nothing parks that model on its endpoint, so the first request loads it. An ownership-checked
/// unload keeps the endpoint stopped. A model the catalog
/// cannot plan (a default row that cannot start as it is set up) parks the fallback instead.
fn start_first(
    supervisor: &mut Supervisor,
    options: &DaemonOptions,
    first: Initial,
) -> Option<resume::Resume> {
    if options.idle {
        supervisor.record_idle_start();
        if first.held {
            supervisor.sleep.block(
                crate::hibernation::Phase::Stopped,
                crate::hibernation::BlockReason::ManuallyUnloaded,
                true,
            );
            supervisor.publish_routing_view();
        } else if !first.resumes {
            supervisor.park_idle_or_fallback(&first.request);
        }
        return first.resumes.then(|| {
            resume::Resume::new(
                first.request,
                first.event,
                supervisor.sleep.admission().epoch(),
            )
        });
    }
    start_initial_model(
        supervisor,
        first.request,
        first.event,
        options.terminal_output,
    );
    None
}

/// Loads the model the last run served, or the default one. A start that fails is not the
/// daemon's: it serves nothing and forgets the remembered model, so the next start tries
/// another.
fn start_initial_model(
    supervisor: &mut Supervisor,
    initial_request: LaunchRequest,
    initial_event: EventKind,
    terminal_output: bool,
) {
    if let Err(e) = supervisor.start_approval_sidecar(EventKind::ApprovalStarted)
        && terminal_output
    {
        error_line!("[inference-brain] approval launch failed: {e}");
    }
    resume::load_initial(supervisor, initial_request, initial_event, terminal_output);
}

/// The longest a turn of the accept loop waits for a connection before it looks at the shutdown
/// flags and the finished handlers again. A connection ends the wait at once; this is only how
/// late a flag set from another thread is seen.
const ACCEPT_IDLE_WAIT: Duration = Duration::from_millis(50);

/// Accepts connections and hands each to a handler thread until a shutdown is requested. The
/// handlers that were started, and what ended the loop if it was not the shutdown. A turn with no
/// connection waiting is `idle`'s: up to its wait for one, never a spin.
fn serve_connections(
    listener: &UnixListener,
    context: &Arc<ConnectionContext>,
    shutdown_requested: &AtomicBool,
    mut idle: IdleTurn,
) -> (Vec<ConnectionTask>, Option<ServeFailure>) {
    let mut tasks = Vec::new();
    while !shutdown_requested.load(Ordering::SeqCst) && !signals::SHUTDOWN.load(Ordering::SeqCst) {
        reap_finished_connection_tasks(&mut tasks);
        if let Err(failure) = accept_one(listener, context, &mut tasks, &mut idle) {
            return (tasks, Some(failure));
        }
    }
    (tasks, None)
}

/// One turn of the accept loop: a connection to serve, or, when none is waiting, the idle turn
/// that a connection ends at once.
fn accept_one(
    listener: &UnixListener,
    context: &Arc<ConnectionContext>,
    tasks: &mut Vec<ConnectionTask>,
    idle: &mut IdleTurn,
) -> Result<(), ServeFailure> {
    match listener.accept() {
        Ok((stream, _)) if tasks.len() >= MAX_CONNECTION_TASKS => {
            idle.accepted();
            reject_connection_at_capacity(stream);
        }
        Ok((stream, _)) => {
            idle.accepted();
            let task = ConnectionTask::spawn(stream, Arc::clone(context))
                .map_err(ServeFailure::Connection)?;
            tasks.push(task);
        }
        Err(error) if error.kind() == ErrorKind::WouldBlock => idle.nothing_pending(listener),
        Err(error) => return Err(ServeFailure::Accept(error)),
    }
    Ok(())
}

/// A daemon that has stopped serving and is shutting down.
struct Running {
    supervisor: Arc<Mutex<Supervisor>>,
    context: Arc<ConnectionContext>,
    watchdog: thread::JoinHandle<()>,
    performance_collector: thread::JoinHandle<()>,
    /// The energy ledger's sampler (`control_plane::energy`).
    energy_sampler: thread::JoinHandle<()>,
    /// The load of the remembered model, if the daemon made one after it began to serve.
    resume: Option<thread::JoinHandle<()>>,
    tasks: Vec<ConnectionTask>,
    socket: PathBuf,
}

impl Running {
    /// Stops the supervisor and its children, joins the daemon's threads, saves the model history
    /// and removes the socket. `serving` is what ended the serving loop, if it was not the
    /// shutdown.
    fn stop(self, serving: Option<ServeFailure>) -> Result<(), DaemonError> {
        let Self {
            supervisor,
            context,
            watchdog,
            performance_collector,
            energy_sampler,
            resume,
            mut tasks,
            socket,
        } = self;
        let terminal_output = context.terminal_output;
        if terminal_output && signals::SHUTDOWN.load(Ordering::SeqCst) {
            error_line!("[inference-brain] shutdown signal received, stopping children");
        }
        // The terminal state and synchronous child cleanup do not depend on Arc
        // destruction: normal connection handlers may still own shared state.
        let stop_failures = {
            let mut supervisor = supervisor.lock_recover();
            supervisor.request_shutdown();
            supervisor.disconnect_event_subscribers();
            supervisor.shutdown()
        };
        let children_stopped = report_stop_failures(stop_failures, terminal_output);
        let context_probe_shutdown = context.context_probe.shutdown();
        let watchdog_shutdown = watchdog.join().map_err(|_| DaemonError::WatchdogPanicked);
        let performance_shutdown = performance_collector
            .join()
            .map_err(|_| DaemonError::CollectorPanicked);
        let energy_shutdown = stop_energy(energy_sampler, &context);
        // The supervisor lock above waited for a load that was under way, so the thread is done.
        let resume_shutdown = resume
            .map(|job| job.join().map_err(|_| DaemonError::ResumePanicked))
            .transpose();
        disconnect_and_join_connection_tasks(&mut tasks);
        let history = supervisor.lock_recover().performance.model_history();
        let history_flush = history
            .flush(true, crate::clock::unix_ms())
            .map_err(DaemonError::HistoryFlush);
        drop(context);
        drop(supervisor);
        // best effort: a stale socket file is replaced by the next bind
        let _ = fs::remove_file(&socket);
        context_probe_shutdown?;
        watchdog_shutdown?;
        performance_shutdown?;
        energy_shutdown?;
        resume_shutdown?;
        history_flush?;
        exit_result(serving, children_stopped)
    }
}

/// Ends the energy sampler and writes what the ledger still holds. The sampler is woken at once
/// (the shutdown flag is already set), joined, and only then is the ledger flushed, so the last
/// tick is in it.
fn stop_energy(
    sampler: thread::JoinHandle<()>,
    context: &ConnectionContext,
) -> Result<(), DaemonError> {
    sampler.thread().unpark();
    let joined = sampler
        .join()
        .map_err(|_| DaemonError::EnergySamplerPanicked);
    let flushed = context
        .control
        .energy()
        .flush(crate::energy::Force::Yes)
        .map_err(DaemonError::EnergyFlush);
    joined.and(flushed)
}

/// The daemon's result once everything is shut down: what ended the serving loop and what could
/// not be stopped, both when both happened.
fn exit_result(
    daemon_error: Option<ServeFailure>,
    children_stopped: Result<(), StopFailures>,
) -> Result<(), DaemonError> {
    match (daemon_error, children_stopped) {
        (None, Ok(())) => Ok(()),
        (Some(serving), Ok(())) => Err(serving.into()),
        (None, Err(stopping)) => Err(stopping.into()),
        (Some(serving), Err(stopping)) => {
            Err(DaemonError::ServingAndStopping { serving, stopping })
        }
    }
}

/// The failures of `Supervisor::shutdown` as the daemon's result. The event log is memory only
/// and the process exits next, and the daemon keeps no log file of its own (the raw logs hold
/// the children's output), so the failure is written to stderr when the daemon has a terminal
/// and becomes the error that gives the process a non-zero exit.
fn report_stop_failures(
    failures: Vec<StopFailure>,
    terminal_output: bool,
) -> Result<(), StopFailures> {
    if failures.is_empty() {
        return Ok(());
    }
    let failures = StopFailures(failures);
    if terminal_output {
        error_line!("[inference-brain] {failures}");
    }
    Err(failures)
}
