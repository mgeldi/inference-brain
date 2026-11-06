//! Polling the daemon for the dashboard: `Fetch<T>`, the state of one part of it, and the worker
//! that refreshes it.
//!
//! `Fetch` is `NotFetched` (nothing asked yet, or fetched only while a screen shows it), `Loaded`,
//! `Failed` (nothing came back, the daemon refused, or the body is not a JSON object; the words to
//! show) or `Unreadable` (the daemon answered but this part is missing or not a document this
//! client can decode).
//!
//! `spawn_refresh_worker` polls `/dashboard` every `interval`, or every `live_interval` while the
//! UI says a request is in flight and the daemon serves the small steady-state reply.
//! `RefreshInterest` tells it what else the UI needs (raw logs, request history) and which revision
//! of the model list the UI holds, so the daemon can leave an unchanged list out. A daemon that
//! answers `404` to the aggregate route is polled route by route. Snapshots reach the UI through a
//! one-slot mailbox that replaces an unread snapshot with a newer one, so a refresh after an action
//! cannot be lost behind a stale queued one.

use super::{DashboardData, Duration, Instant, Path, PathBuf, fetch_component, poll_client};
use crate::http_lite::StatusReply;
use crate::protocol::client::READ_TIMEOUT;
use crate::protocol::energy::{EnergyHistoryDto, HistoryQuery};
// The marker of the shared dashboard contract: the terminal UI, the desktop shell and the
// daemon read the same one key.
use crate::protocol::dashboard::is_unchanged_marker;
use crate::protocol::error::ClientError;
#[cfg(test)]
use crate::sync::CondvarExt;
use crate::sync::LockExt;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

/// One part of the dashboard as the last poll left it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Fetch<T> {
    /// Nothing has been asked for: the first poll is on its way, or this part is fetched only
    /// while the screen shows it (the raw logs, the control calls).
    #[default]
    NotFetched,
    Loaded(T),
    /// The poll failed: nothing came back, the daemon refused, or what came back is not JSON
    /// at all. Carries the words to show, without any `error:` prefix.
    Failed(String),
    /// The daemon answered with a dashboard, and this part of it is missing or is not a
    /// document of this kind: the daemon is there, this client cannot read what it said.
    /// Carries the words to show.
    Unreadable(String),
}

#[cfg(test)]
thread_local! {
    static DECODED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(super) fn reset_decoded() {
    DECODED.with(|decoded| decoded.borrow_mut().clear());
}

/// The parts decoded on this thread since the last reset, one entry per decode.
#[cfg(test)]
pub(super) fn decoded() -> Vec<String> {
    DECODED.with(|decoded| decoded.borrow().clone())
}

impl<T> Fetch<T> {
    pub(super) fn loaded(&self) -> Option<&T> {
        match self {
            Self::Loaded(document) => Some(document),
            Self::NotFetched | Self::Failed(_) | Self::Unreadable(_) => None,
        }
    }
}

impl<T: DeserializeOwned> Fetch<T> {
    /// A part of the `/dashboard` document: an object that decodes as `T`.
    fn component(dashboard: &Value, name: &str) -> Self {
        match dashboard.get(name).filter(|part| part.is_object()) {
            Some(part) => Self::from_document(part, name),
            None => Self::Unreadable(format!("missing dashboard {name}")),
        }
    }

    /// The body of one of the daemon's own routes, or why there is none.
    pub(super) fn from_reply(reply: Result<String, ClientError>) -> Self {
        match reply {
            Ok(body) => Self::from_body(&body),
            Err(error) => Self::Failed(error.to_string()),
        }
    }

    /// A reply body as a part of the dashboard. A JSON object that decodes as `T` is `Loaded`;
    /// one that does not is `Unreadable`, with the decode error. Anything that is not a JSON
    /// object (text, or another kind of JSON value) is `Failed` with the trimmed body as its
    /// words, which is all a client can say about a daemon that does not speak JSON.
    pub(super) fn from_body(body: &str) -> Self {
        match serde_json::from_str::<Value>(body) {
            Ok(document @ Value::Object(_)) => Self::from_document(&document, "reply"),
            _ => Self::Failed(body.trim().to_string()),
        }
    }

    fn from_document(document: &Value, name: &str) -> Self {
        #[cfg(test)]
        DECODED.with(|decoded| decoded.borrow_mut().push(name.to_string()));
        match T::deserialize(document) {
            Ok(decoded) => Self::Loaded(decoded),
            Err(error) => Self::Unreadable(format!("decode the {name}: {error}")),
        }
    }
}

/// The energy history answer and the query it was asked for. The daemon answers an open
/// period with the end of the range aligned up to the step, so the answer's own bounds are
/// not the request: whether the answer is the one the open period asked for, the query that
/// rode to the daemon with it says.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EnergyAnswer {
    /// The query the answer was fetched for.
    pub asked: HistoryQuery,
    /// The answer, with the daemon's aligned bounds.
    pub history: EnergyHistoryDto,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RefreshInterest {
    pub logs: bool,
    pub requests: bool,
    /// The revision of the model list the UI already holds. The daemon then leaves the list
    /// out of `/dashboard` while it is unchanged. `None` asks for the whole payload.
    pub models_rev: Option<u64>,
    /// A request is in flight and the numbers on screen move: poll at the live interval, not
    /// the slow one.
    pub live: bool,
    /// The energy history query while the ENERGY overlay is open; the worker serves it at most
    /// once in a while, and at once when the query changes (a new period).
    pub energy: Option<HistoryQuery>,
}

impl DashboardData {
    pub(super) fn loading() -> Self {
        Self {
            status: Fetch::NotFetched,
            models: Fetch::NotFetched,
            events: Fetch::NotFetched,
            requests: Fetch::NotFetched,
            runtime: Fetch::NotFetched,
            telemetry: Fetch::NotFetched,
            gpu: Fetch::NotFetched,
            context_probe: Fetch::NotFetched,
            raw_logs: Fetch::NotFetched,
            energy_history: Fetch::NotFetched,
            last_refresh: "not refreshed yet".into(),
            generation: None,
            models_revision: None,
            models_unchanged: false,
            transition: Fetch::NotFetched,
            host: None,
            energy: None,
            sampled_at_ms: None,
        }
    }

    #[cfg(all(test, unix))]
    pub(super) fn refresh(socket: &Path) -> Self {
        Self::refresh_interested(socket, RefreshInterest::default())
    }

    fn refresh_interested(socket: &Path, interest: RefreshInterest) -> Self {
        let started = Instant::now();
        let path = crate::protocol::dashboard::dashboard_path(interest.models_rev);
        let response = poll_client(socket).get_text(&path, READ_TIMEOUT);
        let mut data = match response {
            Ok(body) => Self::from_dashboard(&body),
            // Older daemons lack the aggregate endpoint. Other errors must remain visible.
            Err(ClientError::Status(StatusReply { code: 404, .. })) => Self::refresh_legacy(socket),
            Err(error) => Self::failed(&error.to_string()),
        };
        data.raw_logs = if interest.logs {
            fetch_component(socket, "/logs")
        } else {
            Fetch::NotFetched
        };
        data.requests = if interest.requests {
            fetch_component(socket, "/requests")
        } else {
            Fetch::NotFetched
        };
        // The history of a period the overlay is showing, else nothing: the answer a poll that
        // was not asked for would leave behind is no answer at all, and the answer carries
        // the query it was asked for.
        data.energy_history = match interest.energy {
            Some(query) => energy_answer(
                query,
                poll_client(socket).get_text(&query.path(), READ_TIMEOUT),
            ),
            None => Fetch::NotFetched,
        };
        data.last_refresh = format!("refreshed in {} ms", started.elapsed().as_millis());
        data
    }

    pub(super) fn from_dashboard(body: &str) -> Self {
        let dashboard = match serde_json::from_str::<Value>(body) {
            Ok(Value::Object(dashboard)) => Value::Object(dashboard),
            _ => return Self::failed("invalid dashboard JSON"),
        };
        let models_unchanged = dashboard.get("models").is_some_and(is_unchanged_marker);
        Self {
            status: Fetch::component(&dashboard, "status"),
            // The list stays what the UI holds; `AppState::ingest` puts it back.
            models: if models_unchanged {
                Fetch::NotFetched
            } else {
                Fetch::component(&dashboard, "models")
            },
            events: Fetch::component(&dashboard, "events"),
            requests: Fetch::NotFetched,
            runtime: Fetch::component(&dashboard, "runtime"),
            telemetry: Fetch::component(&dashboard, "telemetry"),
            gpu: Fetch::component(&dashboard, "gpu"),
            context_probe: Fetch::component(&dashboard, "context_probe"),
            raw_logs: Fetch::NotFetched,
            energy_history: Fetch::NotFetched,
            last_refresh: String::new(),
            generation: dashboard.get("generation").and_then(Value::as_u64),
            models_revision: dashboard.get("models_revision").and_then(Value::as_u64),
            models_unchanged,
            transition: Fetch::component(&dashboard, "transition"),
            host: dashboard
                .get("host")
                .filter(|host| host.is_object())
                .cloned(),
            energy: dashboard
                .get("energy")
                .filter(|energy| energy.is_object())
                .cloned(),
            sampled_at_ms: dashboard.get("sampled_at_ms").and_then(Value::as_u64),
        }
    }

    fn failed(error: &str) -> Self {
        Self {
            status: Fetch::Failed(error.to_string()),
            models: Fetch::Failed(error.to_string()),
            events: Fetch::Failed(error.to_string()),
            runtime: Fetch::Failed(error.to_string()),
            telemetry: Fetch::Failed(error.to_string()),
            gpu: Fetch::Failed(error.to_string()),
            context_probe: Fetch::Failed(error.to_string()),
            ..Self::loading()
        }
    }

    fn refresh_legacy(socket: &Path) -> Self {
        let runtime = fetch_component(socket, "/runtime");
        Self {
            status: fetch_component(socket, "/status"),
            models: fetch_component(socket, "/models"),
            events: fetch_component(socket, "/events"),
            runtime,
            telemetry: fetch_component(socket, "/telemetry"),
            gpu: fetch_component(socket, "/gpu"),
            context_probe: fetch_component(socket, "/context-probe"),
            ..Self::loading()
        }
    }
}

/// The energy answer a poll keeps: the history with the query it was asked for. The daemon
/// answers with the range's end aligned up to the step, so the answer's own bounds are not
/// the request; the carried query is what the overlay compares against.
fn energy_answer(query: HistoryQuery, reply: Result<String, ClientError>) -> Fetch<EnergyAnswer> {
    match Fetch::<EnergyHistoryDto>::from_reply(reply) {
        Fetch::Loaded(history) => Fetch::Loaded(EnergyAnswer {
            asked: query,
            history,
        }),
        Fetch::Failed(words) => Fetch::Failed(words),
        Fetch::Unreadable(words) => Fetch::Unreadable(words),
        Fetch::NotFetched => Fetch::NotFetched,
    }
}

/// The energy history a poll should serve: nothing while the last answer for the same query
/// is younger than `interval`; the query itself when it changed (a new period) or aged out.
fn energy_gate(
    query: Option<HistoryQuery>,
    last: Option<&(HistoryQuery, Instant)>,
    interval: Duration,
) -> Option<HistoryQuery> {
    let query = query?;
    match last {
        Some((last, at)) if query == *last && *at + interval > Instant::now() => None,
        _ => Some(query),
    }
}

/// The wake queue holds one pending interest and the mailbox one snapshot, the
/// newest; a paused UI cannot accumulate snapshots and never sees stale state
/// once a fresher one exists.
///
/// The dashboard is polled every `interval`, or every `live_interval` while the UI says
/// (`RefreshInterest::live`) that a request is in flight and the daemon is one that serves
/// the small steady-state reply. The energy history is served at most once per
/// `energy_interval`, and at once when the query changes.
pub(super) fn spawn_refresh_worker(
    socket: PathBuf,
    interval: Duration,
    live_interval: Duration,
    energy_interval: Duration,
) -> (SyncSender<RefreshInterest>, SnapshotReceiver) {
    let (wake_tx, wake_rx) = mpsc::sync_channel::<RefreshInterest>(1);
    let (data_tx, data_rx) = snapshot_mailbox();
    thread::spawn(move || {
        let mut interest = RefreshInterest::default();
        // An old daemon answers a query string with 404, and one that just restarted may
        // number its list differently, so a revision is named only right after a poll that
        // advertised one. A failed poll, or an old daemon, advertises none.
        let mut advertised = false;
        let mut last_energy: Option<(HistoryQuery, Instant)> = None;
        loop {
            let asked = RefreshInterest {
                models_rev: interest.models_rev.filter(|_| advertised),
                ..interest
            };
            let asked = RefreshInterest {
                energy: energy_gate(asked.energy, last_energy.as_ref(), energy_interval),
                ..asked
            };
            let snapshot = DashboardData::refresh_interested(&socket, asked);
            if let Some(query) = asked.energy {
                last_energy = Some((query, Instant::now()));
            }
            advertised = snapshot.models_revision.is_some();
            if !data_tx.publish(snapshot) {
                return;
            }
            // The fast pace is for a daemon that serves the small steady-state reply (it
            // advertised a models revision). One that does not would send a whole snapshot,
            // or nine reads, four times a second.
            let pace = if interest.live && advertised {
                live_interval
            } else {
                interval
            };
            match wake_rx.recv_timeout(pace) {
                Ok(next) => interest = next,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            while let Ok(next) = wake_rx.try_recv() {
                interest = next;
            }
        }
    });
    (wake_tx, data_rx)
}

/// One-slot mailbox from the refresh worker to the UI. Unlike a bounded
/// channel, a snapshot the UI has not consumed yet is replaced by a newer one
/// rather than the newer one being dropped, so a post-action refresh cannot be
/// lost behind a stale queued snapshot. Both ends report the other's absence
/// like the `mpsc` types do.
struct SnapshotMailbox {
    state: Mutex<MailboxState>,
    changed: Condvar,
}

struct MailboxState {
    snapshot: Option<DashboardData>,
    sender_alive: bool,
    receiver_alive: bool,
}

struct SnapshotSender(Arc<SnapshotMailbox>);
pub(super) struct SnapshotReceiver(Arc<SnapshotMailbox>);

fn snapshot_mailbox() -> (SnapshotSender, SnapshotReceiver) {
    let mailbox = Arc::new(SnapshotMailbox {
        state: Mutex::new(MailboxState {
            snapshot: None,
            sender_alive: true,
            receiver_alive: true,
        }),
        changed: Condvar::new(),
    });
    (
        SnapshotSender(Arc::clone(&mailbox)),
        SnapshotReceiver(mailbox),
    )
}

impl SnapshotSender {
    /// Replaces any unread snapshot; returns false once the receiver is gone.
    fn publish(&self, snapshot: DashboardData) -> bool {
        let mut state = self.0.state.lock_recover();
        if !state.receiver_alive {
            return false;
        }
        state.snapshot = Some(snapshot);
        self.0.changed.notify_all();
        true
    }
}

impl Drop for SnapshotSender {
    fn drop(&mut self) {
        self.0.state.lock_recover().sender_alive = false;
        self.0.changed.notify_all();
    }
}

impl SnapshotReceiver {
    pub(super) fn try_recv(&self) -> Result<DashboardData, mpsc::TryRecvError> {
        let mut state = self.0.state.lock_recover();
        match state.snapshot.take() {
            Some(snapshot) => Ok(snapshot),
            None if state.sender_alive => Err(mpsc::TryRecvError::Empty),
            None => Err(mpsc::TryRecvError::Disconnected),
        }
    }

    #[cfg(test)]
    pub(super) fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> Result<DashboardData, mpsc::RecvTimeoutError> {
        let deadline = Instant::now() + timeout;
        let mut state = self.0.state.lock_recover();
        loop {
            if let Some(snapshot) = state.snapshot.take() {
                return Ok(snapshot);
            }
            if !state.sender_alive {
                return Err(mpsc::RecvTimeoutError::Disconnected);
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err(mpsc::RecvTimeoutError::Timeout);
            };
            state = self.0.changed.wait_timeout_recover(state, remaining).0;
        }
    }
}

impl Drop for SnapshotReceiver {
    fn drop(&mut self) {
        self.0.state.lock_recover().receiver_alive = false;
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::platform::ipc::UnixListener;
    use crate::protocol::energy::{HistoryQuery, Step};
    use crate::protocol::status::StatusDto;
    use crate::testkit::TempDir;
    use std::io::{Read, Write};

    /// A history that decodes: nothing measured, no tariff.
    const MIN_ENERGY: &str = r#"{"from_ms":86400000,"to_ms":172800000,"step":"1d","now_ms":172800000,"sources":{},"totals":{"recorded_s":0,"cpu_s":0,"gpu_s":0,"span_s":86400},"prices":[],"buckets":[],"owners":[]}"#;

    /// The running fixture: a snapshot with an energy component and no action traffic.
    const RUNNING: &str = include_str!("../../tests/fixtures/tui/running.json");

    /// Answers one request per entry of `paths`, in order, and fails the test on any other.
    /// `/dashboard` is answered with `dashboard_status` and a minimal dashboard.
    fn serve_paths(listener: &UnixListener, paths: &[&str], dashboard_status: u16) {
        for path in paths {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            stream.read_to_string(&mut request).unwrap();
            assert!(request.starts_with(&format!("GET {path} ")), "{request}");
            let status = if *path == "/dashboard" {
                dashboard_status
            } else {
                200
            };
            let body = if *path == "/dashboard" {
                r#"{"generation":3,"status":{},"models":{},"events":{},"runtime":{"slots":[]},"telemetry":{},"gpu":{},"context_probe":{},"transition":{"state":"idle"}}"#
            } else if path.starts_with("/energy/history") {
                MIN_ENERGY
            } else {
                "{}"
            };
            write!(
                stream,
                "HTTP/1.1 {status} response\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    }

    fn fake_daemon(
        paths: Vec<&'static str>,
        dashboard_status: u16,
    ) -> (TempDir, PathBuf, thread::JoinHandle<()>) {
        // a short path: a Unix socket address holds about 100 bytes
        let dir = TempDir::new("dash");
        let socket = dir.join("s");
        let listener = UnixListener::bind(&socket).unwrap();
        let worker = thread::spawn(move || serve_paths(&listener, &paths, dashboard_status));
        (dir, socket, worker)
    }

    #[test]
    fn optional_panes_are_fetched_only_when_requested() {
        let query = HistoryQuery {
            from_ms: 86_400_000,
            to_ms: 172_800_000,
            step: Step::Day,
        };
        for (interest, paths) in [
            (RefreshInterest::default(), vec!["/dashboard"]),
            (
                RefreshInterest {
                    logs: true,
                    ..RefreshInterest::default()
                },
                vec!["/dashboard", "/logs"],
            ),
            (
                RefreshInterest {
                    requests: true,
                    ..RefreshInterest::default()
                },
                vec!["/dashboard", "/requests"],
            ),
            (
                RefreshInterest {
                    energy: Some(query),
                    ..RefreshInterest::default()
                },
                vec![
                    "/dashboard",
                    "/energy/history?from_ms=86400000&to_ms=172800000&step=1d",
                ],
            ),
        ] {
            let (_dir, socket, worker) = fake_daemon(paths, 200);
            let data = DashboardData::refresh_interested(&socket, interest);
            assert_eq!(data.generation, Some(3));
            assert_eq!(
                data.raw_logs == Fetch::Loaded(serde_json::json!({})),
                interest.logs
            );
            assert_eq!(
                data.requests == Fetch::Loaded(serde_json::json!({})),
                interest.requests
            );
            assert_eq!(
                matches!(&data.energy_history, Fetch::Loaded(_)),
                interest.energy.is_some(),
                "{:?}",
                data.energy_history
            );
            worker.join().unwrap();
        }
    }

    #[test]
    fn the_energy_gate_serves_a_new_query_at_once_and_throttles_the_same_one() {
        let query = HistoryQuery {
            from_ms: 0,
            to_ms: 60_000,
            step: Step::Minute,
        };
        let none = HistoryQuery {
            from_ms: 0,
            to_ms: 120_000,
            step: Step::Minute,
        };
        let fresh = (query, Instant::now());
        // No query, no fetch.
        assert_eq!(
            energy_gate(None, Some(&fresh), Duration::from_secs(30)),
            None
        );
        // The same query served moments ago is not served again.
        assert_eq!(
            energy_gate(Some(query), Some(&fresh), Duration::from_secs(30)),
            None
        );
        // A new period, or an answer that has aged out, is served at once.
        assert_eq!(
            energy_gate(Some(none), Some(&fresh), Duration::from_secs(30)),
            Some(none)
        );
        let aged = (
            query,
            Instant::now().checked_sub(Duration::from_secs(31)).unwrap(),
        );
        assert_eq!(
            energy_gate(Some(query), Some(&aged), Duration::from_secs(30)),
            Some(query)
        );
        // Nothing answered yet is served at once.
        assert_eq!(
            energy_gate(Some(query), None, Duration::from_secs(30)),
            Some(query)
        );
    }

    /// Serves `dashboard` and `history` to every request until stopped, counting the polls of
    /// `/dashboard` and of `/energy/history` apart.
    fn serve_pacing(
        listener: &UnixListener,
        stopping: &std::sync::atomic::AtomicBool,
        dashboards: &std::sync::atomic::AtomicUsize,
        histories: &std::sync::atomic::AtomicUsize,
        bodies: &(&str, &str),
    ) {
        use std::sync::atomic::Ordering;
        while !stopping.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                // negative assertion: bounded observation window
                thread::sleep(Duration::from_millis(2));
                continue;
            };
            let mut request = String::new();
            stream.read_to_string(&mut request).unwrap();
            let (counter, body) = if request.starts_with("GET /energy/history") {
                (histories, bodies.1)
            } else {
                (dashboards, bodies.0)
            };
            counter.fetch_add(1, Ordering::SeqCst);
            write!(
                stream,
                "HTTP/1.1 200 response\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    }

    #[test]
    fn the_energy_history_is_throttled_and_a_new_period_is_served_at_once() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        // a short path: a Unix socket address holds about 100 bytes
        let dir = TempDir::new("energy");
        let socket = dir.join("s");
        let listener = UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let dashboards = Arc::new(AtomicUsize::new(0));
        let histories = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (d, h, s) = (
            Arc::clone(&dashboards),
            Arc::clone(&histories),
            Arc::clone(&stop),
        );
        let bodies = (RUNNING.to_string(), MIN_ENERGY.to_string());
        let daemon = thread::spawn(move || {
            let bodies = (bodies.0.as_str(), bodies.1.as_str());
            serve_pacing(&listener, &s, &d, &h, &bodies)
        });

        let (wake, data) = spawn_refresh_worker(
            socket,
            Duration::from_secs(60),
            Duration::from_secs(60),
            Duration::from_secs(5),
        );
        let wait = Duration::from_secs(5);
        // The first snapshot comes without an open overlay: the history is not fetched.
        data.recv_timeout(wait).unwrap();
        assert_eq!(histories.load(Ordering::SeqCst), 0);

        let period = || RefreshInterest {
            energy: Some(HistoryQuery {
                from_ms: 86_400_000,
                to_ms: 172_800_000,
                step: Step::Day,
            }),
            ..RefreshInterest::default()
        };
        // The period the overlay just opened is served at once ...
        wake.send(period()).unwrap();
        data.recv_timeout(wait).unwrap();
        assert_eq!(histories.load(Ordering::SeqCst), 1);
        // ... and the same period asked again within the interval is not fetched again.
        wake.send(period()).unwrap();
        data.recv_timeout(wait).unwrap();
        assert_eq!(
            histories.load(Ordering::SeqCst),
            1,
            "the unchanged period was fetched again"
        );
        // A new period is served at once, inside the interval.
        wake.send(RefreshInterest {
            energy: Some(HistoryQuery {
                from_ms: 86_400_000,
                to_ms: 259_200_000,
                step: Step::Day,
            }),
            ..RefreshInterest::default()
        })
        .unwrap();
        data.recv_timeout(wait).unwrap();
        assert_eq!(histories.load(Ordering::SeqCst), 2);

        stop.store(true, Ordering::SeqCst);
        daemon.join().unwrap();
        drop(wake);
        drop(data);
    }

    /// Serves `/dashboard` with generation 1, 2, 3, ... and reports every
    /// accepted request before waiting for permission to answer it, so a test
    /// knows exactly which snapshot the worker has already published.
    fn gated_dashboard_daemon(
        responses: u64,
    ) -> (
        TempDir,
        PathBuf,
        mpsc::Receiver<u64>,
        mpsc::Sender<()>,
        thread::JoinHandle<()>,
    ) {
        // a short path: a Unix socket address holds about 100 bytes
        let dir = TempDir::new("gated");
        let socket = dir.join("s");
        let listener = UnixListener::bind(&socket).unwrap();
        let (accepted_tx, accepted_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let daemon = thread::spawn(move || {
            for generation in 1..=responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = String::new();
                stream.read_to_string(&mut request).unwrap();
                assert!(request.starts_with("GET /dashboard "), "{request}");
                accepted_tx.send(generation).unwrap();
                let _ = release_rx.recv();
                let body = format!(
                    r#"{{"generation":{generation},"status":{{}},"models":{{}},"events":{{}},"runtime":{{"slots":[]}},"telemetry":{{}},"gpu":{{}},"context_probe":{{}},"transition":{{}}}}"#
                );
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (dir, socket, accepted_rx, release_tx, daemon)
    }

    #[test]
    fn newest_snapshot_replaces_an_unread_older_one() {
        let (_dir, socket, accepted, release, daemon) = gated_dashboard_daemon(4);
        let (wake_tx, data_rx) = spawn_refresh_worker(
            socket,
            Duration::from_secs(60),
            Duration::from_secs(60),
            Duration::from_secs(60),
        );
        let wait = Duration::from_secs(5);

        // The initial refresh is consumed normally.
        assert_eq!(accepted.recv_timeout(wait).unwrap(), 1);
        release.send(()).unwrap();
        assert_eq!(data_rx.recv_timeout(wait).unwrap().generation, Some(1));

        // Refresh 2 is a wake. While the daemon holds its reply, the next wake
        // is already queued, so the worker starts refresh 3 immediately after
        // publishing snapshot 2; the same again for refresh 4. Accepting
        // request 4 therefore proves snapshots 2 and 3 were both published
        // while the UI read nothing.
        wake_tx.send(RefreshInterest::default()).unwrap();
        assert_eq!(accepted.recv_timeout(wait).unwrap(), 2);
        wake_tx.send(RefreshInterest::default()).unwrap();
        release.send(()).unwrap();
        assert_eq!(accepted.recv_timeout(wait).unwrap(), 3);
        wake_tx.send(RefreshInterest::default()).unwrap();
        release.send(()).unwrap();
        assert_eq!(accepted.recv_timeout(wait).unwrap(), 4);

        let unread = data_rx.try_recv().expect("a snapshot is pending");
        assert_eq!(unread.generation, Some(3), "an older snapshot survived");
        assert!(matches!(data_rx.try_recv(), Err(mpsc::TryRecvError::Empty)));

        release.send(()).unwrap();
        daemon.join().unwrap();
        drop(wake_tx);
        drop(data_rx);
    }

    #[test]
    fn unavailable_dashboard_remains_an_error_without_legacy_fallback() {
        let (_dir, socket, worker) = fake_daemon(vec!["/dashboard"], 503);
        let data = DashboardData::refresh(&socket);
        assert!(
            matches!(&data.status, Fetch::Failed(message) if message.starts_with("HTTP 503:")),
            "{:?}",
            data.status
        );
        worker.join().unwrap();
    }

    #[test]
    fn only_missing_dashboard_uses_legacy_reads() {
        let (_dir, socket, worker) = fake_daemon(
            vec![
                "/dashboard",
                "/runtime",
                "/status",
                "/models",
                "/events",
                "/telemetry",
                "/gpu",
                "/context-probe",
            ],
            404,
        );
        let data = DashboardData::refresh(&socket);
        assert_eq!(data.status, Fetch::Loaded(StatusDto::default()));
        worker.join().unwrap();
    }
}

#[cfg(all(test, unix))]
mod models_rev_tests {
    use super::*;
    use crate::platform::ipc::UnixListener;
    use crate::testkit::TempDir;
    use crate::tui::AppState;
    use std::io::{Read, Write};

    const RUNNING: &str = include_str!("../../tests/fixtures/tui/running.json");
    const OLD_DAEMON: &str = include_str!("../../tests/fixtures/tui/old-daemon.json");

    /// Answers one request per `(status, body)` in order and returns the request lines it saw.
    fn scripted_daemon(
        script: Vec<(u16, String)>,
    ) -> (TempDir, PathBuf, thread::JoinHandle<Vec<String>>) {
        // a short path: a Unix socket address holds about 100 bytes
        let dir = TempDir::new("rev");
        let socket = dir.join("s");
        let listener = UnixListener::bind(&socket).unwrap();
        let daemon = thread::spawn(move || {
            let mut seen = Vec::new();
            for (status, body) in script {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = String::new();
                stream.read_to_string(&mut request).unwrap();
                seen.push(request.lines().next().unwrap_or_default().to_string());
                write!(
                    stream,
                    "HTTP/1.1 {status} response\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            seen
        });
        (dir, socket, daemon)
    }

    fn with_models(body: &str, models: Value) -> String {
        let mut value: Value = serde_json::from_str(body).unwrap();
        value["models"] = models;
        value.to_string()
    }

    fn ask(revision: u64) -> RefreshInterest {
        RefreshInterest {
            models_rev: Some(revision),
            ..RefreshInterest::default()
        }
    }

    /// Serves `body` to every request until `stopping` is set, counting the `/dashboard` polls
    /// in `seen`. The listener does not block, so a stop is noticed within milliseconds.
    fn serve_counting(
        listener: &UnixListener,
        stopping: &std::sync::atomic::AtomicBool,
        seen: &std::sync::atomic::AtomicUsize,
        body: &str,
    ) {
        use std::sync::atomic::Ordering;
        while !stopping.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(2));
                continue;
            };
            let mut request = String::new();
            stream.read_to_string(&mut request).unwrap();
            if request.starts_with("GET /dashboard") {
                seen.fetch_add(1, Ordering::SeqCst);
            }
            write!(
                stream,
                "HTTP/1.1 200 response\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    }

    /// Serves `body` to every request until stopped, counting the `/dashboard` polls.
    fn counting_daemon(
        body: &str,
    ) -> (
        TempDir,
        PathBuf,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<std::sync::atomic::AtomicBool>,
        thread::JoinHandle<()>,
    ) {
        use std::sync::atomic::{AtomicBool, AtomicUsize};
        // a short path: a Unix socket address holds about 100 bytes
        let dir = TempDir::new("pace");
        let socket = dir.join("s");
        let listener = UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let polls = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (seen, stopping, body) = (Arc::clone(&polls), Arc::clone(&stop), body.to_string());
        let daemon = thread::spawn(move || serve_counting(&listener, &stopping, &seen, &body));
        (dir, socket, polls, stop, daemon)
    }

    fn live() -> RefreshInterest {
        RefreshInterest {
            live: true,
            ..RefreshInterest::default()
        }
    }

    #[test]
    fn a_live_request_is_polled_at_the_live_interval_and_only_while_it_lasts() {
        use std::sync::atomic::Ordering;
        let (_dir, socket, polls, stop, daemon) = counting_daemon(RUNNING);
        let (wake, data) = spawn_refresh_worker(
            socket,
            Duration::from_secs(60),
            Duration::from_millis(20),
            Duration::from_secs(60),
        );
        let wait = Duration::from_secs(5);
        data.recv_timeout(wait).unwrap();
        // The daemon advertised its list's revision, so it gets the fast pace.
        wake.send(live()).unwrap();
        for _ in 0..5 {
            data.recv_timeout(wait).expect("a fast snapshot");
        }
        // Not live any more: the slow pace returns, and nothing arrives in the next while.
        wake.send(RefreshInterest::default()).unwrap();
        while data.recv_timeout(Duration::from_millis(200)).is_ok() {}
        let settled = polls.load(Ordering::SeqCst);
        thread::sleep(Duration::from_millis(300));
        assert_eq!(polls.load(Ordering::SeqCst), settled, "still polling fast");

        stop.store(true, Ordering::SeqCst);
        daemon.join().unwrap();
        drop(wake);
        drop(data);
    }

    #[test]
    fn a_daemon_that_does_not_advertise_a_revision_is_never_polled_fast() {
        use std::sync::atomic::Ordering;
        // An old daemon: the plain dashboard works, a query string is a 404 and the TUI falls
        // back to nine reads. Four times a second of that is not asked for.
        let (_dir, socket, polls, stop, daemon) = counting_daemon(OLD_DAEMON);
        let (wake, data) = spawn_refresh_worker(
            socket,
            Duration::from_secs(60),
            Duration::from_millis(20),
            Duration::from_secs(60),
        );
        let wait = Duration::from_secs(5);
        data.recv_timeout(wait).unwrap();
        wake.send(live()).unwrap();
        // The wake itself asks for one snapshot; then it is the slow pace.
        data.recv_timeout(wait).unwrap();
        assert!(data.recv_timeout(Duration::from_millis(400)).is_err());
        assert!(
            polls.load(Ordering::SeqCst) <= 3,
            "{}",
            polls.load(Ordering::SeqCst)
        );

        stop.store(true, Ordering::SeqCst);
        daemon.join().unwrap();
        drop(wake);
        drop(data);
    }

    #[test]
    fn models_rev_is_sent_only_after_daemon_advertises_it() {
        let revision = serde_json::from_str::<Value>(RUNNING).unwrap()["models_revision"]
            .as_u64()
            .expect("the fixture names its list's revision");
        let unchanged = with_models(RUNNING, serde_json::json!({"unchanged": true}));
        let (_dir, socket, daemon) = scripted_daemon(vec![
            (200, RUNNING.to_string()),
            (200, unchanged),
            (503, "{}".to_string()),
            (200, RUNNING.to_string()),
            (
                200,
                with_models(RUNNING, serde_json::json!({"unchanged": true})),
            ),
        ]);
        let (wake, data) = spawn_refresh_worker(
            socket,
            Duration::from_secs(60),
            Duration::from_secs(60),
            Duration::from_secs(60),
        );
        let wait = Duration::from_secs(5);

        // Nothing has been advertised yet: a plain poll.
        assert_eq!(
            data.recv_timeout(wait).unwrap().models_revision,
            Some(revision)
        );
        // It advertised one, so the next poll names it, and gets the list left out.
        wake.send(ask(revision)).unwrap();
        let unchanged = data.recv_timeout(wait).unwrap();
        assert!(unchanged.models_unchanged);
        assert_eq!(unchanged.models_revision, Some(revision));
        // This poll fails (503). A failed poll advertises nothing, so the UI's stale revision
        // is dropped: the poll after it is plain again, though the UI still asks for it.
        wake.send(ask(revision)).unwrap();
        assert_eq!(data.recv_timeout(wait).unwrap().models_revision, None);
        wake.send(ask(revision)).unwrap();
        assert_eq!(
            data.recv_timeout(wait).unwrap().models_revision,
            Some(revision)
        );
        wake.send(ask(revision)).unwrap();
        assert!(data.recv_timeout(wait).unwrap().models_unchanged);

        let seen = daemon.join().unwrap();
        let query = format!("GET /dashboard?models_rev={revision} ");
        assert_eq!(seen.len(), 5, "{seen:?}");
        for (index, line) in seen.iter().enumerate() {
            let named = matches!(index, 1 | 2 | 4);
            assert_eq!(line.starts_with(&query), named, "request {index}: {line}");
            assert!(line.starts_with("GET /dashboard"), "{line}");
        }
        drop(wake);
        drop(data);
    }

    #[test]
    fn an_old_daemon_is_never_sent_a_query() {
        let (_dir, socket, daemon) = scripted_daemon(vec![
            (200, OLD_DAEMON.to_string()),
            (200, OLD_DAEMON.to_string()),
        ]);
        let (wake, data) = spawn_refresh_worker(
            socket,
            Duration::from_secs(60),
            Duration::from_secs(60),
            Duration::from_secs(60),
        );
        let wait = Duration::from_secs(5);
        assert_eq!(data.recv_timeout(wait).unwrap().models_revision, None);
        wake.send(ask(9)).unwrap();
        assert_eq!(data.recv_timeout(wait).unwrap().models_revision, None);
        let seen = daemon.join().unwrap();
        assert!(
            seen.iter()
                .all(|line| line.starts_with("GET /dashboard HTTP")),
            "{seen:?}"
        );
        drop(wake);
        drop(data);
    }

    #[test]
    fn an_unchanged_answer_keeps_the_list_the_state_holds() {
        let mut state = AppState::loading();
        state.ingest(DashboardData::from_dashboard(RUNNING));
        let list = state.data.models.clone();
        let revision = state.data.models_revision;
        assert!(
            matches!(&list, Fetch::Loaded(models) if models.models.len() > 3),
            "the fixture carries a real list"
        );
        assert!(revision.is_some(), "the fixture names its list revision");

        let unchanged = with_models(RUNNING, serde_json::json!({"unchanged": true}));
        state.ingest(DashboardData::from_dashboard(&unchanged));
        assert_eq!(state.data.models, list);
        assert_eq!(state.data.models_revision, revision);

        // A failed poll leaves no revision to name, so the next poll asks for the whole list.
        state.ingest(DashboardData::failed("connection refused"));
        assert_eq!(state.data.models_revision, None);
    }

    #[test]
    fn a_list_is_not_mistaken_for_the_unchanged_marker() {
        assert!(!DashboardData::from_dashboard(RUNNING).models_unchanged);
        assert!(!DashboardData::from_dashboard(OLD_DAEMON).models_unchanged);
        assert!(!DashboardData::loading().models_unchanged);
        assert!(!DashboardData::failed("boom").models_unchanged);
    }
}
