//! The accept loop's idle turn: a request is taken the moment it arrives, not at the end of a
//! pause, and the loop still sees its shutdown flag while nobody connects.
//!
//! The loop runs here as the daemon runs it (`serve_connections` on a non-blocking listener, a
//! real connection context), without a model or a gateway; requests go through the client the
//! window and `ib` use.
use crate::config;
use crate::context_probe::ContextProbeManager;
use crate::daemon::connection::test_connection_context_using;
use crate::daemon::connections::{ConnectionTask, disconnect_and_join_connection_tasks};
use crate::daemon::{ACCEPT_IDLE_WAIT, serve_connections};
use crate::gpu::GpuCollector;
use crate::platform::ipc::{UnixListener, UnixStream};
use crate::protocol::client::ControlClient;
use crate::supervisor::Supervisor;
use crate::telemetry::RequestHistory;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// The control socket of a daemon that has an accept loop and nothing else.
struct AcceptLoop {
    _temp: TempDir,
    socket: PathBuf,
    shutdown: Arc<AtomicBool>,
    serving: Option<thread::JoinHandle<Vec<ConnectionTask>>>,
}

impl AcceptLoop {
    /// Starts the loop with `idle_wait` as the longest an idle turn waits.
    fn start(idle_wait: Duration) -> Self {
        let temp = TempDir::new("daemon-accept-wait");
        let socket = temp.join("control.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let shutdown = Arc::new(AtomicBool::new(false));
        let config = config::parse_config(include_str!(
            "../../../tests/fixtures/supervisor-catalog.toml"
        ))
        .unwrap();
        let context = Arc::new(test_connection_context_using(
            Arc::new(Mutex::new(Supervisor::new(config, None))),
            Arc::new(Mutex::new(RequestHistory::new(8))),
            Arc::new(GpuCollector::new()),
            Arc::new(ContextProbeManager::new(temp.join("probes"))),
            Some(Arc::clone(&shutdown)),
        ));
        let flag = Arc::clone(&shutdown);
        let serving = thread::spawn(move || {
            let (tasks, failure) = serve_connections(&listener, &context, &flag, idle_wait);
            assert!(failure.is_none(), "the accept loop failed");
            tasks
        });
        Self {
            _temp: temp,
            socket,
            shutdown,
            serving: Some(serving),
        }
    }

    /// One request to `/status`, answered or the test fails after `PATIENCE`.
    fn ask_status(&self) {
        ControlClient::new(&self.socket)
            .get_text("/status", PATIENCE)
            .unwrap();
    }

    /// Asks the loop to end, wakes it with a connection in case its wait is long, and joins it
    /// and the handlers it started.
    fn finish(mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        drop(UnixStream::connect(&self.socket));
        let serving = self.serving.take().unwrap();
        let mut tasks = serving.join().unwrap();
        disconnect_and_join_connection_tasks(&mut tasks);
    }
}

impl Drop for AcceptLoop {
    /// A test that fails leaves the flag set, so the threads of its control plane end.
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
}

#[test]
fn a_request_is_taken_the_moment_it_arrives_however_long_the_idle_wait_is() {
    // An idle turn that slept (or polled and then slept) would hold the second request, which
    // arrives while the loop is idle, for the whole ten minutes, and the client gives up first.
    let daemon = AcceptLoop::start(PATIENCE * 20);

    for _ in 0..20 {
        daemon.ask_status();
    }

    daemon.finish();
}

#[test]
fn the_loop_sees_its_shutdown_flag_while_nobody_connects() {
    let daemon = AcceptLoop::start(ACCEPT_IDLE_WAIT);
    daemon.ask_status();
    let serving = daemon.serving.as_ref().unwrap();

    daemon.shutdown.store(true, Ordering::SeqCst);

    wait_until("the accept loop to return", PATIENCE, || {
        serving.is_finished()
    });
    daemon.finish();
}

#[test]
fn a_request_to_an_idle_daemon_does_not_wait_for_the_idle_turn_to_end() {
    let daemon = AcceptLoop::start(ACCEPT_IDLE_WAIT);
    for _ in 0..5 {
        daemon.ask_status();
    }

    let mut round_trips: Vec<Duration> = (0..50)
        .map(|_| {
            let started = Instant::now();
            daemon.ask_status();
            started.elapsed()
        })
        .collect();
    round_trips.sort();

    // One request after another lands just after the loop has begun an idle turn, so a loop that
    // sleeps the turn out answers each at about the whole `ACCEPT_IDLE_WAIT`. The median, and
    // half of it as the bar, keep a busy machine from failing a loop that does not wait.
    let median = round_trips[round_trips.len() / 2];
    assert!(
        median < ACCEPT_IDLE_WAIT / 2,
        "the median of 50 round trips was {median:?} (fastest {:?}, slowest {:?}): each waited for \
         the idle turn of {ACCEPT_IDLE_WAIT:?} to end",
        round_trips[0],
        round_trips[round_trips.len() - 1],
    );
    daemon.finish();
}
