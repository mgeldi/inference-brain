//! When a launched model counts as ready: `StartupProgress`, the per-launch record of the start,
//! and the watchers that feed it. `StartupProgress::snapshot` is the status document's `startup`,
//! and `TransitionSnapshot` its `transition`.
//!
//! A backend whose spec declares `ReadinessSpec::Http` is polled on its health endpoint
//! (`spawn_http_readiness_watcher`) and, with `monitor_after_ready`, watched afterwards. One that
//! declares `ReadinessSpec::Log` is read from its log (`observe_line`, its spec's markers); its
//! log watcher only enforces the deadline, recorded and not latched: a later ready observation
//! still wins. Ready means warm: the first watcher to see the model serve claims the launch's one
//! prompt-cache restore (`begin_cache_restore`), and the model stays `restoring_cache` until
//! `spawn_cache_restore` ends. A `ReadinessWatcher` holds each thread; dropping it cancels.
//!
//! Locks: a launch's `StartupProgress` lock is taken before the `transition` lock, never after.
//! `StartupProgress::publish` writes the phase to the transition while its caller holds the
//! progress lock, and the transition lock takes no other lock.

use crate::backend_http::fetch_body_with;
use crate::backend_kind::BackendKind;
use crate::backend_kind::capabilities::HttpReadiness;
use crate::backend_kind::engine::{LogMarkers, ReadinessSpec};
use crate::http_lite::{HttpError, Limits};
use crate::platform::stdio::error_line;
use crate::prompt_cache::CacheState;
use crate::protocol::status::{StartupState, TransitionDto, TransitionPhase, TransitionState};
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventLog, EventRecord, EventSeverity};
use crate::units::Port;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

mod refusal;

pub(crate) type TransitionHandle = Arc<Mutex<TransitionSnapshot>>;

/// Why a readiness probe, or the check after a cache restore, did not confirm a backend. The
/// `Display` text of each variant is the message the readiness code reported before this type
/// existed; it is what a stalled launch shows in the status document.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ReadinessError {
    /// The health request failed or the backend did not answer `200`.
    #[error(transparent)]
    Http(HttpError),
    #[error("invalid readiness JSON: {0}")]
    InvalidJson(#[source] serde_json::Error),
    #[error("readiness field `{field}` must equal `{expected}`, got {actual:?}")]
    FieldMismatch {
        field: &'static str,
        expected: &'static str,
        actual: Option<String>,
    },
    #[error("readiness field `{field}` must equal `{expected}`, got {actual:?}")]
    BoolFieldMismatch {
        field: &'static str,
        expected: bool,
        actual: Option<bool>,
    },
    #[error("health response does not provide a typed serving observation")]
    NoServingObservation,
    /// Where the last probe error stands before any probe has completed.
    #[error("no probe completed")]
    NoProbeCompleted,
    /// A probe that answered "not ready" with nothing more to say; only a test probe does.
    #[cfg(test)]
    #[error("not ready")]
    ProbeNotReady,
    #[error("post-restore readiness cancelled")]
    RestoreCancelled,
    #[error("post-restore readiness timed out before confirming idle")]
    RestoreTimedOut,
    #[error("post-restore readiness failed: {0}")]
    RestoreNotReady(#[source] Box<ReadinessError>),
    #[error("post-restore idle confirmation failed: {0}")]
    RestoreIdleUnreachable(#[source] HttpError),
    #[error("invalid post-restore idle JSON: {0}")]
    RestoreIdleInvalidJson(#[source] serde_json::Error),
    #[error("post-restore idle field `{field}` must be a boolean")]
    RestoreIdleField { field: &'static str },
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TransitionSnapshot {
    pub generation: u64,
    pub phase: TransitionPhase,
    pub requested_model: Option<String>,
    pub active_model: Option<String>,
    pub error: Option<String>,
}

impl TransitionSnapshot {
    /// The transition as `/status` serves it.
    pub(crate) fn dto(&self) -> TransitionDto {
        TransitionDto {
            generation: self.generation,
            phase: self.phase,
            requested_model: self.requested_model.clone(),
            active_model: self.active_model.clone(),
            error: self.error.clone(),
            state: if self.phase.is_moving() {
                TransitionState::Running
            } else {
                TransitionState::Idle
            },
            action: self.requested_model.clone(),
        }
    }
}

/// Where the HTTP readiness of a backend is probed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HttpTarget {
    pub(crate) port: Port,
    pub(crate) readiness: HttpReadiness,
}

/// Where the watchers of one launch report: its start-up state, the event log and, unless the
/// daemon is quiet, the console.
#[derive(Clone)]
pub(crate) struct LaunchReporter {
    pub(crate) model: String,
    pub(crate) progress: Arc<Mutex<StartupProgress>>,
    pub(crate) events: Arc<Mutex<EventLog>>,
    pub(crate) terminal_output: bool,
}

impl LaunchReporter {
    /// Puts an event about the launch's model in the log.
    fn record(
        &self,
        kind: EventKind,
        severity: EventSeverity,
        message: String,
        duration_ms: Option<u128>,
    ) {
        self.events.lock_recover().record(EventRecord {
            kind,
            severity,
            message,
            model: Some(self.model.clone()),
            pid: None,
            duration_ms,
            preflight_facts: None,
        });
    }

    /// A start-up event: on the console unless the daemon is quiet, and in the log.
    pub(crate) fn announce(&self, kind: EventKind, severity: EventSeverity, message: String) {
        if self.terminal_output {
            error_line!("[inference-brain] model={} {message}", self.model);
        }
        self.record(kind, severity, message, None);
    }
}

/// Polls a backend's health endpoint until it serves, then, for a backend whose HTTP wrapper can
/// outlive its engine, keeps watching that it still does.
pub(crate) fn spawn_http_readiness_watcher(
    target: HttpTarget,
    reporter: LaunchReporter,
    restore: Option<crate::prompt_cache::CacheLaunch>,
) -> ReadinessWatcher {
    ReadinessWatcher::spawn(
        |cancelled, wake| HttpWatch {
            target,
            reporter,
            restore,
            cancelled,
            wake,
        },
        HttpWatch::run,
    )
}

/// The state of one HTTP readiness watcher thread.
struct HttpWatch {
    target: HttpTarget,
    reporter: LaunchReporter,
    restore: Option<crate::prompt_cache::CacheLaunch>,
    cancelled: Arc<AtomicBool>,
    wake: std::sync::mpsc::Receiver<()>,
}

impl HttpWatch {
    fn run(mut self) {
        let HttpTarget { port, readiness } = self.target;
        let started_at = Instant::now();
        let outcome = poll_http_readiness(
            readiness,
            &self.cancelled,
            Poll {
                probe: |remaining| http_get_ready(port, readiness, remaining),
                wait: |interval| self.wake.recv_timeout(interval).is_ok(),
                elapsed: || started_at.elapsed(),
                on_deadline: |error: String| self.report_deadline(error, started_at),
            },
        );
        if outcome != PollOutcome::Ready {
            return;
        }
        if !self.cancelled.load(Ordering::SeqCst) {
            self.start_serving();
        }
        // The HTTP wrapper may outlive the native engine. Its startup success
        // is history, not evidence that the engine is still serving now.
        if readiness.monitor_after_ready {
            self.monitor_serving();
        }
    }

    fn report_deadline(&self, error: String, started_at: Instant) {
        self.reporter
            .progress
            .lock_recover()
            .record_readiness_timeout(error.clone());
        self.reporter.record(
            EventKind::ReadinessTimeout,
            EventSeverity::Error,
            error,
            Some(started_at.elapsed().as_millis()),
        );
    }

    /// The API serves: claims the cache restore, if the launch has one, and publishes ready.
    fn start_serving(&mut self) {
        let (event, claimed_restore) = {
            let mut state = self.reporter.progress.lock_recover();
            // The API is now serving. Claim before observing/publishing ready,
            // under the same lock used by both log watchers and status reads.
            let claimed = self.restore.is_some() && state.begin_cache_restore();
            (state.observe_http_ready(self.target.readiness), claimed)
        };
        if claimed_restore && let Some(restore) = self.restore.take() {
            spawn_cache_restore(restore, self.reporter.clone(), Some(self.target));
        }
        if let Some(event) = event {
            self.reporter
                .announce(EventKind::StartupMarker, EventSeverity::Info, event);
        }
    }

    /// Once a second, until cancelled: whether the backend still serves.
    fn monitor_serving(&self) {
        while !self.cancelled.load(Ordering::SeqCst) {
            if self.wake.recv_timeout(Duration::from_secs(1)).is_ok() {
                break;
            }
            // The restore worker owns the final health observation while
            // restoring. An older parallel health reply must not override
            // its post-restore observation and release cold readiness.
            if self
                .reporter
                .progress
                .lock_recover()
                .cache_restore_pending()
            {
                continue;
            }
            let observation = http_get_serving_observation(self.target.port, self.target.readiness);
            if self.cancelled.load(Ordering::SeqCst) {
                break;
            }
            if let Some((kind, severity, message)) = self.serving_event(observation) {
                self.reporter.announce(kind, severity, message);
            }
        }
    }

    fn serving_event(
        &self,
        observation: Result<Option<String>, ReadinessError>,
    ) -> Option<(EventKind, EventSeverity, String)> {
        let mut state = self.reporter.progress.lock_recover();
        match observation {
            Ok(Some(error)) => state
                .observe_http_unavailable(error)
                .map(|message| (EventKind::BackendUnavailable, EventSeverity::Error, message)),
            Ok(None) => state
                .observe_http_ready(self.target.readiness)
                .map(|message| (EventKind::BackendReady, EventSeverity::Info, message)),
            // A slow or dropped health request alone does not prove
            // that the native engine has exited.
            Err(_) => None,
        }
    }
}

/// HTTP and log readiness use the same per-launch claim in StartupProgress.
/// Run the claimed operation off-thread so log pipes keep draining while a large
/// disk checkpoint is restored. HTTP readiness requires a fresh serving reply
/// before releasing the pending restore, including when the restore fails.
pub(crate) fn spawn_cache_restore(
    restore: crate::prompt_cache::CacheLaunch,
    reporter: LaunchReporter,
    http_readiness: Option<HttpTarget>,
) {
    std::thread::spawn(move || run_cache_restore(&restore, &reporter, http_readiness));
}

fn run_cache_restore(
    restore: &crate::prompt_cache::CacheLaunch,
    reporter: &LaunchReporter,
    http_readiness: Option<HttpTarget>,
) {
    {
        let mut state = reporter.progress.lock_recover();
        if state.cancelled {
            state.cache_restore_pending = false;
            return;
        }
    }
    let outcome = crate::prompt_cache::restore_launch(restore);
    let health_error = http_readiness.and_then(|target| {
        wait_for_cache_restore_ready(target.port, target.readiness, &reporter.progress).err()
    });
    let unavailable = {
        let mut state = reporter.progress.lock_recover();
        let unavailable = health_error.and_then(|error| {
            state.cache_restore_readiness_failed = true;
            state.observe_http_unavailable(error.to_string())
        });
        state.finish_cache_restore(outcome.clone());
        unavailable
    };
    if let Some(message) = unavailable {
        reporter.announce(EventKind::BackendUnavailable, EventSeverity::Error, message);
    }
    report_cache_restore(reporter, &outcome);
}

/// The event for a finished restore; a cache that is switched off has nothing to report.
fn report_cache_restore(
    reporter: &LaunchReporter,
    outcome: &crate::prompt_cache::PromptCacheOutcome,
) {
    if outcome.state == CacheState::Skipped && outcome.detail.as_deref() == Some("disabled") {
        return;
    }
    let detail = outcome
        .detail
        .as_ref()
        .map(|detail| format!(" detail={detail}"))
        .unwrap_or_default();
    let message = format!(
        "{} state={} bytes={} elapsed_ms={}{detail}",
        reporter.model, outcome.state, outcome.bytes, outcome.duration_ms
    );
    if reporter.terminal_output {
        error_line!("[inference-brain] prompt_cache_restored {message}");
    }
    reporter.record(
        EventKind::PromptCacheRestored,
        if outcome.is_failure() {
            EventSeverity::Warn
        } else {
            EventSeverity::Info
        },
        message,
        Some(outcome.duration_ms),
    );
}

/// Waits after a restore until the engine says it serves and is idle. Like the serving watcher,
/// only an explicit answer of the engine fails at once (a typed negative in a valid health
/// document, or an idle document without its field); a probe that timed out, was refused or
/// read a document it could not parse is asked again until the deadline, because a busy
/// engine that just restored a large slot may answer late.
fn wait_for_cache_restore_ready(
    port: Port,
    readiness: HttpReadiness,
    progress: &Mutex<StartupProgress>,
) -> Result<(), ReadinessError> {
    let deadline = Instant::now() + readiness.timeout.min(Duration::from_secs(1_800));
    loop {
        if progress.lock_recover().cancelled {
            return Err(ReadinessError::RestoreCancelled);
        }
        if deadline.saturating_duration_since(Instant::now()).is_zero() {
            return Err(ReadinessError::RestoreTimedOut);
        }
        match restore_probe(port, readiness, deadline) {
            Ok(RestoreProbe::Idle) => return Ok(()),
            Ok(RestoreProbe::Busy) => {}
            Err(error) if is_transport_failure(&error) => {}
            Err(error) => return Err(error),
        }
        std::thread::sleep(
            deadline
                .saturating_duration_since(Instant::now())
                .min(PROBE_PAUSE),
        );
    }
}

/// What one round of the post-restore check saw.
enum RestoreProbe {
    Idle,
    Busy,
}

/// One round of the post-restore check: health, then (for an engine with an idle probe) idle,
/// then health again, each within what is left of `deadline`.
fn restore_probe(
    port: Port,
    readiness: HttpReadiness,
    deadline: Instant,
) -> Result<RestoreProbe, ReadinessError> {
    let budget = || {
        deadline
            .saturating_duration_since(Instant::now())
            .min(PROBE_BUDGET)
    };
    http_get_ready(port, readiness, budget())
        .map_err(|error| ReadinessError::RestoreNotReady(Box::new(error)))?;
    let Some(idle) = readiness.restore_idle else {
        return Ok(RestoreProbe::Idle);
    };
    let body =
        health_body(port, idle.path, budget()).map_err(ReadinessError::RestoreIdleUnreachable)?;
    let value: serde_json::Value =
        serde_json::from_str(&body).map_err(ReadinessError::RestoreIdleInvalidJson)?;
    let mut is_idle = true;
    for (field, expected) in idle.required_json_bool_fields {
        let actual = value
            .get(*field)
            .and_then(serde_json::Value::as_bool)
            .ok_or(ReadinessError::RestoreIdleField { field })?;
        is_idle &= actual == *expected;
    }
    if !is_idle {
        return Ok(RestoreProbe::Busy);
    }
    http_get_ready(port, readiness, budget())
        .map_err(|error| ReadinessError::RestoreNotReady(Box::new(error)))?;
    Ok(RestoreProbe::Idle)
}

/// A probe that got no answer of the engine to judge: the request failed (timeout, refused,
/// not `200`, bad framing) or its body was not JSON. The serving watcher ignores the same.
fn is_transport_failure(error: &ReadinessError) -> bool {
    match error {
        ReadinessError::RestoreNotReady(inner) => matches!(
            **inner,
            ReadinessError::Http(_) | ReadinessError::InvalidJson(_)
        ),
        ReadinessError::RestoreIdleUnreachable(_) | ReadinessError::RestoreIdleInvalidJson(_) => {
            true
        }
        _ => false,
    }
}

/// Log-governed backends still have an explicit deadline, recorded once when it
/// passes. The watcher keeps observing after it: nothing stops the child at the
/// deadline, so a marker that arrives late still means the backend serves.
/// Cancellation is shared with the normal stop path.
pub(crate) fn spawn_log_readiness_watcher(
    timeout: Duration,
    model: String,
    progress: Arc<Mutex<StartupProgress>>,
    events: Arc<Mutex<EventLog>>,
) -> ReadinessWatcher {
    ReadinessWatcher::spawn(
        |cancelled, wake| LogWatch {
            timeout,
            reporter: LaunchReporter {
                model,
                progress,
                events,
                terminal_output: false,
            },
            cancelled,
            wake,
        },
        LogWatch::run,
    )
}

/// The state of one log readiness watcher thread.
struct LogWatch {
    timeout: Duration,
    reporter: LaunchReporter,
    cancelled: Arc<AtomicBool>,
    wake: std::sync::mpsc::Receiver<()>,
}

impl LogWatch {
    fn run(self) {
        let started = Instant::now();
        let mut deadline_recorded = false;
        loop {
            if self.cancelled.load(Ordering::SeqCst) {
                return;
            }
            let remaining = self.timeout.saturating_sub(started.elapsed());
            let mut state = self.reporter.progress.lock_recover();
            if Self::is_settled(&state) {
                return;
            }
            if remaining.is_zero() && !deadline_recorded {
                deadline_recorded = true;
                self.record_deadline(&mut state, started);
            }
            drop(state);
            let pause = Duration::from_millis(100);
            let pause = if remaining.is_zero() {
                pause
            } else {
                remaining.min(pause)
            };
            if self.wake.recv_timeout(pause).is_ok() {
                return;
            }
        }
    }

    /// Nothing is left to watch: the launch was cancelled, or its marker was seen. Once the
    /// marker is seen the deadline is met; a claimed restore publishes warm readiness itself
    /// when it finishes.
    fn is_settled(state: &StartupProgress) -> bool {
        state.cancelled || state.ready_ms.is_some()
    }

    /// Records, once, that the readiness deadline passed with `state` still not ready.
    fn record_deadline(&self, state: &mut StartupProgress, started: Instant) {
        let marker = state
            .last_marker
            .as_deref()
            .unwrap_or("no readiness marker received");
        let error = format!(
            "readiness timed out after {} ms: {marker}",
            self.timeout.as_millis()
        );
        state.record_readiness_timeout(error.clone());
        self.reporter.record(
            EventKind::ReadinessTimeout,
            EventSeverity::Error,
            error,
            Some(started.elapsed().as_millis()),
        );
    }
}

#[derive(Debug)]
pub(crate) struct ReadinessWatcher {
    cancelled: Arc<AtomicBool>,
    wake: Sender<()>,
    handle: Option<JoinHandle<()>>,
}

impl ReadinessWatcher {
    /// Runs a watcher on its own thread, the thread this handle owns: `build` makes the watcher
    /// from the cancel flag and the wake channel the handle keeps the other ends of.
    fn spawn<W: Send + 'static>(
        build: impl FnOnce(Arc<AtomicBool>, std::sync::mpsc::Receiver<()>) -> W,
        run: impl FnOnce(W) + Send + 'static,
    ) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let (wake, receiver) = std::sync::mpsc::channel();
        let watch = build(Arc::clone(&cancelled), receiver);
        let handle = std::thread::spawn(move || run(watch));
        Self {
            cancelled,
            wake,
            handle: Some(handle),
        }
    }

    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        // best effort: the watcher already ended
        let _ = self.wake.send(());
    }

    pub(crate) fn join(mut self) {
        if let Some(handle) = self.handle.take() {
            // best effort: a panicking watcher already printed its panic
            let _ = handle.join();
        }
    }
}

/// A watcher keeps probing past its deadline until cancelled, so one dropped
/// without `cancel()` would otherwise be an unbounded thread.
impl Drop for ReadinessWatcher {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PollOutcome {
    Ready,
    Cancelled,
}

const PROBE_BUDGET: Duration = Duration::from_millis(500);
const PROBE_PAUSE: Duration = Duration::from_millis(250);
/// A health or idle document is small; a backend that sends more than this is not answering one.
const HEALTH_MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// What a readiness poll does: probe once, wait between probes (true when told to stop), tell
/// the time since the start, and hear that the deadline passed. A test substitutes each.
struct Poll<Probe, Wait, Elapsed, Deadline>
where
    Probe: FnMut(Duration) -> Result<(), ReadinessError>,
    Wait: FnMut(Duration) -> bool,
    Elapsed: Fn() -> Duration,
    Deadline: FnMut(String),
{
    probe: Probe,
    wait: Wait,
    elapsed: Elapsed,
    on_deadline: Deadline,
}

/// Probe until ready or cancelled. The deadline is reported once through
/// `on_deadline` when it passes; probing continues past it, because a backend
/// that is still loading is the backend that will serve, and a late answer must
/// be observed rather than discarded.
fn poll_http_readiness<Probe, Wait, Elapsed, Deadline>(
    readiness: HttpReadiness,
    cancelled: &AtomicBool,
    poll: Poll<Probe, Wait, Elapsed, Deadline>,
) -> PollOutcome
where
    Probe: FnMut(Duration) -> Result<(), ReadinessError>,
    Wait: FnMut(Duration) -> bool,
    Elapsed: Fn() -> Duration,
    Deadline: FnMut(String),
{
    let Poll {
        mut probe,
        mut wait,
        elapsed,
        mut on_deadline,
    } = poll;
    let mut last_error = ReadinessError::NoProbeCompleted;
    let mut deadline_recorded = false;
    let budget = |remaining: Duration, full: Duration| {
        if remaining.is_zero() {
            full
        } else {
            remaining.min(full)
        }
    };
    loop {
        if cancelled.load(Ordering::SeqCst) {
            return PollOutcome::Cancelled;
        }
        let remaining = readiness.timeout.saturating_sub(elapsed());
        if remaining.is_zero() && !deadline_recorded {
            deadline_recorded = true;
            on_deadline(format!(
                "readiness timed out after {} ms: {last_error}",
                readiness.timeout.as_millis()
            ));
        }
        let result = probe(budget(remaining, PROBE_BUDGET));
        if cancelled.load(Ordering::SeqCst) {
            return PollOutcome::Cancelled;
        }
        match result {
            Ok(()) => return PollOutcome::Ready,
            Err(error) => last_error = error,
        }
        let remaining = readiness.timeout.saturating_sub(elapsed());
        if wait(budget(remaining, PROBE_PAUSE)) {
            return PollOutcome::Cancelled;
        }
    }
}

#[cfg(test)]
pub(crate) fn run_http_readiness_poll<Probe, Wait, Elapsed>(
    readiness: HttpReadiness,
    cancelled: &AtomicBool,
    mut probe: Probe,
    wait: Wait,
    elapsed: Elapsed,
) -> bool
where
    Probe: FnMut() -> bool,
    Wait: FnMut(Duration) -> bool,
    Elapsed: Fn() -> Duration,
{
    poll_http_readiness(
        readiness,
        cancelled,
        Poll {
            probe: |_| {
                if probe() {
                    Ok(())
                } else {
                    Err(ReadinessError::ProbeNotReady)
                }
            },
            wait,
            elapsed,
            on_deadline: |_| {},
        },
    ) == PollOutcome::Ready
}

/// The body of a health or idle probe: `200` only, and no more than a health document needs.
fn health_body(port: Port, path: &str, timeout: Duration) -> Result<String, HttpError> {
    fetch_body_with(port, path, &Limits::new(timeout, HEALTH_MAX_RESPONSE_BYTES))
}

fn http_get_ready(
    port: Port,
    readiness: HttpReadiness,
    timeout: Duration,
) -> Result<(), ReadinessError> {
    let body = health_body(port, readiness.path, timeout).map_err(ReadinessError::Http)?;
    validate_readiness_body(readiness, &body)
}

/// Only an explicit typed negative in a valid health document revokes
/// readiness. Network errors and malformed documents leave the last observed
/// serving state alone, rather than falsely calling a busy engine crashed.
fn http_get_serving_observation(
    port: Port,
    readiness: HttpReadiness,
) -> Result<Option<String>, ReadinessError> {
    let body = health_body(port, readiness.path, PROBE_BUDGET).map_err(ReadinessError::Http)?;
    if validate_readiness_body(readiness, &body).is_ok() {
        return Ok(None);
    }
    let value: serde_json::Value =
        serde_json::from_str(&body).map_err(ReadinessError::InvalidJson)?;
    for (field, expected) in readiness.required_json_bool_fields {
        if value.get(*field).and_then(serde_json::Value::as_bool) == Some(!expected) {
            return Ok(Some(format!(
                "native engine unavailable: {} reports {field}={}; HTTP server remains running",
                readiness.path, !expected
            )));
        }
    }
    Err(ReadinessError::NoServingObservation)
}

/// What a readiness probe makes of a backend that answers `response`, bytes as given.
#[cfg(all(test, unix))]
pub(crate) fn validate_http_readiness_response(
    readiness: HttpReadiness,
    response: &str,
) -> Result<(), ReadinessError> {
    let server = crate::testkit::serve_once(vec![response.as_bytes().to_vec()]);
    http_get_ready(Port::from(server.port), readiness, Duration::from_secs(5))
}

fn validate_readiness_body(readiness: HttpReadiness, body: &str) -> Result<(), ReadinessError> {
    if readiness.required_json_fields.is_empty() && readiness.required_json_bool_fields.is_empty() {
        return Ok(());
    }
    let body =
        serde_json::from_str::<serde_json::Value>(body).map_err(ReadinessError::InvalidJson)?;
    for (field, expected) in readiness.required_json_fields {
        let actual = body.get(field).and_then(serde_json::Value::as_str);
        if actual != Some(expected) {
            return Err(ReadinessError::FieldMismatch {
                field,
                expected,
                actual: actual.map(str::to_owned),
            });
        }
    }
    for (field, expected) in readiness.required_json_bool_fields {
        let actual = body.get(field).and_then(serde_json::Value::as_bool);
        if actual != Some(*expected) {
            return Err(ReadinessError::BoolFieldMismatch {
                field,
                expected: *expected,
                actual,
            });
        }
    }
    Ok(())
}

/// The markers of llama.cpp's log, which the tests of the log watcher feed.
#[cfg(test)]
pub(crate) fn llama_markers() -> LogMarkers {
    match BackendKind::LlamaCpp.spec().readiness {
        ReadinessSpec::Log(markers) => markers,
        ReadinessSpec::Http(_) => unreachable!("llama.cpp reads its log"),
    }
}

#[derive(Debug)]
pub(crate) struct StartupProgress {
    started_at: Instant,
    pub(crate) main_loop_ms: Option<u128>,
    pub(crate) slots_idle_ms: Option<u128>,
    pub(crate) ready_ms: Option<u128>,
    pub(crate) last_marker: Option<String>,
    /// A restore claimed by a readiness watcher and not yet finished. While this is
    /// set the model answers HTTP but its prompt is still cold, so it must not
    /// be reported ready: a client that polls status would race the restore.
    cache_restore_pending: bool,
    cache_restore: Option<crate::prompt_cache::PromptCacheOutcome>,
    /// Failed health/idle confirmation makes this launch unavailable until a
    /// restart. A later loaded=true alone cannot prove an unfinished restore idle.
    cache_restore_readiness_failed: bool,
    /// The lines of the engine's log that mean it is up, for an engine whose readiness is read
    /// from its log; `None` for one that is polled over HTTP, whose log says nothing here.
    markers: Option<LogMarkers>,
    /// The readiness deadline passed before the backend answered. Recorded, not
    /// latched: nothing stops the child at the deadline, so a later ready
    /// observation still wins and this only remains visible in the snapshot.
    readiness_timeout: Option<String>,
    /// What a line of the engine's output starts with when it is the engine's own refusal of the
    /// start (`BackendKind::refusal_prefix`), and the reason the first such line stated.
    refusal_prefix: Option<&'static str>,
    refusal: Option<String>,
    /// Latest loss of serving readiness inside a still-running HTTP wrapper.
    runtime_unavailable: Option<String>,
    cancelled: bool,
    transition: Option<(TransitionHandle, u64)>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct StartupSnapshot {
    pub(crate) state: StartupState,
    pub(crate) elapsed_ms: u128,
    pub(crate) main_loop_ms: Option<u128>,
    pub(crate) slots_idle_ms: Option<u128>,
    pub(crate) ready_ms: Option<u128>,
    pub(crate) last_marker: Option<String>,
    pub(crate) last_error: Option<String>,
    pub(crate) deadline_exceeded: bool,
    pub(crate) prompt_cache: Option<crate::prompt_cache::PromptCacheOutcome>,
}

impl StartupProgress {
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::new_for_backend(BackendKind::LlamaCpp)
    }

    pub(crate) fn new_for_backend(backend: BackendKind) -> Self {
        Self {
            started_at: Instant::now(),
            main_loop_ms: None,
            slots_idle_ms: None,
            ready_ms: None,
            last_marker: None,
            cache_restore_pending: false,
            cache_restore: None,
            cache_restore_readiness_failed: false,
            markers: match backend.spec().readiness {
                ReadinessSpec::Log(markers) => Some(markers),
                ReadinessSpec::Http(_) => None,
            },
            readiness_timeout: None,
            refusal_prefix: backend.refusal_prefix(),
            refusal: None,
            runtime_unavailable: None,
            cancelled: false,
            transition: None,
        }
    }

    /// Claim the one restore this launch gets. HTTP and both log watchers share
    /// this state; only the first serving observation may claim it.
    pub(crate) fn begin_cache_restore(&mut self) -> bool {
        if self.cancelled || self.cache_restore_pending || self.cache_restore.is_some() {
            return false;
        }
        self.cache_restore_pending = true;
        self.publish(TransitionPhase::RestoringCache, None);
        true
    }

    pub(crate) fn finish_cache_restore(
        &mut self,
        outcome: crate::prompt_cache::PromptCacheOutcome,
    ) {
        self.cache_restore_pending = false;
        self.cache_restore = Some(outcome);
        if self.is_ready() {
            self.publish(TransitionPhase::Ready, None);
        }
    }

    pub(crate) fn is_ready(&self) -> bool {
        self.ready_ms.is_some()
            && self.runtime_unavailable.is_none()
            && !self.cache_restore_pending
            && !self.cancelled
    }

    pub(crate) fn observe_line(&mut self, line: &str) -> Option<String> {
        self.observe_line_at(line, self.started_at.elapsed())
    }

    #[cfg(test)]
    pub(crate) fn observe_backend_ready_at(
        &mut self,
        backend: BackendKind,
        elapsed: Duration,
    ) -> Option<String> {
        let readiness = backend.spec().readiness.http()?;
        self.observe_http_ready_at(readiness, elapsed)
    }

    pub(crate) fn observe_http_ready(&mut self, readiness: HttpReadiness) -> Option<String> {
        self.observe_http_ready_at(readiness, self.started_at.elapsed())
    }

    pub(crate) fn observe_http_ready_at(
        &mut self,
        readiness: HttpReadiness,
        elapsed: Duration,
    ) -> Option<String> {
        if self.cancelled || self.cache_restore_readiness_failed {
            return None;
        }
        if self.ready_ms.is_some() {
            self.runtime_unavailable.take()?;
            self.last_marker = Some(readiness.ready_marker.to_string());
            self.publish(
                if self.cache_restore_pending {
                    TransitionPhase::RestoringCache
                } else {
                    TransitionPhase::Ready
                },
                None,
            );
            return Some(format!("backend serving again: {}", readiness.ready_marker));
        }
        let elapsed_ms = elapsed.as_millis();
        self.ready_ms = Some(elapsed_ms);
        self.last_marker = Some(readiness.ready_marker.to_string());
        if !self.cache_restore_pending {
            self.publish(TransitionPhase::Ready, None);
        }
        Some(format!("startup_marker=ready elapsed_ms={elapsed_ms}"))
    }

    pub(crate) fn observe_http_unavailable(&mut self, error: String) -> Option<String> {
        if self.cancelled || self.ready_ms.is_none() || self.runtime_unavailable.is_some() {
            return None;
        }
        self.runtime_unavailable = Some(error.clone());
        self.last_marker = Some(error.clone());
        self.publish(TransitionPhase::Failed, Some(error.clone()));
        Some(error)
    }

    pub(crate) fn observe_line_at(&mut self, line: &str, elapsed: Duration) -> Option<String> {
        let markers = self.markers?;
        if self.cancelled {
            return None;
        }
        let elapsed_ms = elapsed.as_millis();
        if line.contains(markers.main_loop) && self.main_loop_ms.is_none() {
            self.main_loop_ms = Some(elapsed_ms);
            self.last_marker = Some(markers.main_loop.to_string());
            return Some(format!("startup_marker=main_loop elapsed_ms={elapsed_ms}"));
        }
        if line.contains(markers.slots_idle) && self.slots_idle_ms.is_none() {
            self.slots_idle_ms = Some(elapsed_ms);
            self.ready_ms = Some(elapsed_ms);
            self.last_marker = Some(markers.slots_idle.to_string());
            return Some(format!("startup_marker=ready elapsed_ms={elapsed_ms}"));
        }
        if self.ready_ms.is_some() {
            return None;
        }
        let marker = markers
            .listening
            .iter()
            .find(|marker| line.contains(**marker))?;
        self.ready_ms = Some(elapsed_ms);
        self.last_marker = Some((*marker).to_owned());
        Some(format!("startup_marker=ready elapsed_ms={elapsed_ms}"))
    }

    pub(crate) fn attach_transition(&mut self, transition: TransitionHandle) {
        let generation = transition.lock_recover().generation;
        self.transition = Some((transition, generation));
    }

    pub(crate) fn publish(&self, phase: TransitionPhase, error: Option<String>) {
        if let Some((transition, generation)) = &self.transition {
            let mut state = transition.lock_recover();
            if state.generation == *generation {
                state.phase = phase;
                state.error = error;
            }
        }
    }

    pub(crate) fn cancel(&mut self) {
        self.cancelled = true;
    }

    pub(crate) fn cache_restore_pending(&self) -> bool {
        self.cache_restore_pending
    }

    /// The deadline passed without a ready observation. The launch reads as
    /// failed until the backend answers; a later ready observation clears the
    /// phase and leaves the timeout recorded in the snapshot.
    pub(crate) fn record_readiness_timeout(&mut self, error: String) {
        if self.cancelled || self.ready_ms.is_some() {
            return;
        }
        self.last_marker = Some(error.clone());
        self.readiness_timeout = Some(error.clone());
        self.publish(TransitionPhase::Failed, Some(error));
    }

    pub(crate) fn snapshot(&self) -> StartupSnapshot {
        // A cancelled launch (stopped, crashed, lent) is no longer late: its deadline is
        // history, kept only as `last_error`.
        let state = if self.cancelled {
            StartupState::Cancelled
        } else if self.runtime_unavailable.is_some() {
            StartupState::Unavailable
        } else if self.ready_ms.is_none()
            && (self.readiness_timeout.is_some() || self.refusal.is_some())
        {
            StartupState::Failed
        } else if self.ready_ms.is_some() && self.cache_restore_pending {
            StartupState::RestoringCache
        } else if self.ready_ms.is_some() {
            StartupState::Ready
        } else if self.main_loop_ms.is_some() {
            StartupState::MainLoop
        } else {
            StartupState::Starting
        };
        StartupSnapshot {
            state,
            elapsed_ms: self
                .ready_ms
                .unwrap_or_else(|| self.started_at.elapsed().as_millis()),
            main_loop_ms: self.main_loop_ms,
            slots_idle_ms: self.slots_idle_ms,
            ready_ms: self.ready_ms,
            last_marker: self.last_marker.clone(),
            last_error: self
                .runtime_unavailable
                .clone()
                .or_else(|| self.refusal.clone().filter(|_| self.ready_ms.is_none()))
                .or_else(|| self.readiness_timeout.clone()),
            deadline_exceeded: self.readiness_timeout.is_some() && !self.cancelled,
            prompt_cache: self.cache_restore.clone(),
        }
    }
}

#[cfg(test)]
mod limits_tests;

#[cfg(test)]
mod markers_tests;

#[cfg(test)]
mod refusal_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::testkit::{PATIENCE, TempDir, wait_until};

    #[test]
    fn strata_health_must_be_loaded_with_a_typed_boolean() {
        let r = BackendKind::Strata.spec().readiness.http().unwrap();
        for body in [
            r#"{"status":"ok","loaded":false}"#,
            r#"{"status":"ok","loaded":"true"}"#,
            r#"{"status":"ok"}"#,
            r#"{"status":"error","loaded":true}"#,
        ] {
            assert!(validate_readiness_body(r, body).is_err(), "{body}");
        }
        validate_readiness_body(r, r#"{"status":"ok","loaded":true}"#).unwrap();
    }

    /// A health answer whose framing cannot be trusted is no answer: the poll keeps waiting
    /// and the serving monitor leaves the last observed state alone.
    #[test]
    fn readiness_treats_a_malformed_content_length_as_not_ready() {
        let readiness = BackendKind::NInfer.spec().readiness.http().unwrap();
        let server = crate::testkit::serve_once(vec![
            b"HTTP/1.1 200 OK\r\nContent-Length: 1x\r\nConnection: close\r\n\r\n{}".to_vec(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 1x\r\nConnection: close\r\n\r\n{}".to_vec(),
        ]);

        let ready = http_get_ready(Port::from(server.port), readiness, Duration::from_secs(2));
        let observed = http_get_serving_observation(Port::from(server.port), readiness);

        for error in [ready.unwrap_err(), observed.unwrap_err()] {
            assert!(
                matches!(
                    error,
                    ReadinessError::Http(HttpError::InvalidContentLength(_))
                ),
                "{error:?}"
            );
            assert_eq!(error.to_string(), "invalid Content-Length: 1x");
        }
    }

    #[test]
    fn error_text_is_unchanged() {
        let json = serde_json::from_str::<serde_json::Value>("{").unwrap_err();
        let json_text = json.to_string();
        let cases = [
            (
                ReadinessError::Http(HttpError::Timeout),
                "request deadline exceeded".to_owned(),
            ),
            (
                ReadinessError::InvalidJson(json),
                format!("invalid readiness JSON: {json_text}"),
            ),
            (
                ReadinessError::FieldMismatch {
                    field: "status",
                    expected: "ok",
                    actual: Some("loading".into()),
                },
                "readiness field `status` must equal `ok`, got Some(\"loading\")".to_owned(),
            ),
            (
                ReadinessError::FieldMismatch {
                    field: "status",
                    expected: "ok",
                    actual: None,
                },
                "readiness field `status` must equal `ok`, got None".to_owned(),
            ),
            (
                ReadinessError::BoolFieldMismatch {
                    field: "loaded",
                    expected: true,
                    actual: Some(false),
                },
                "readiness field `loaded` must equal `true`, got Some(false)".to_owned(),
            ),
            (
                ReadinessError::NoServingObservation,
                "health response does not provide a typed serving observation".to_owned(),
            ),
            (
                ReadinessError::NoProbeCompleted,
                "no probe completed".to_owned(),
            ),
            (ReadinessError::ProbeNotReady, "not ready".to_owned()),
            (
                ReadinessError::RestoreCancelled,
                "post-restore readiness cancelled".to_owned(),
            ),
            (
                ReadinessError::RestoreTimedOut,
                "post-restore readiness timed out before confirming idle".to_owned(),
            ),
            (
                ReadinessError::RestoreNotReady(Box::new(ReadinessError::Http(HttpError::Timeout))),
                "post-restore readiness failed: request deadline exceeded".to_owned(),
            ),
            (
                ReadinessError::RestoreIdleUnreachable(HttpError::Timeout),
                "post-restore idle confirmation failed: request deadline exceeded".to_owned(),
            ),
            (
                ReadinessError::RestoreIdleInvalidJson(
                    serde_json::from_str::<serde_json::Value>("{").unwrap_err(),
                ),
                format!("invalid post-restore idle JSON: {json_text}"),
            ),
            (
                ReadinessError::RestoreIdleField { field: "idle" },
                "post-restore idle field `idle` must be a boolean".to_owned(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    /// A late or broken answer right after a restore is asked again; the engine that then
    /// says it serves and is idle is ready, not unavailable.
    #[test]
    fn restore_wait_retries_a_probe_that_got_no_answer() {
        let readiness = BackendKind::Strata.spec().readiness.http().unwrap();
        let loaded = crate::testkit::http_ok(r#"{"status":"ok","loaded":true}"#);
        let server = crate::testkit::serve_once(vec![
            b"HTTP/1.1 200 OK\r\nContent-Length: 1x\r\nConnection: close\r\n\r\n{}".to_vec(),
            loaded.clone(),
            crate::testkit::http_ok("not json"),
            loaded.clone(),
            crate::testkit::http_ok(r#"{"busy":false}"#),
            loaded,
        ]);
        let progress = Mutex::new(StartupProgress::new_for_backend(BackendKind::Strata));

        wait_for_cache_restore_ready(Port::from(server.port), readiness, &progress).unwrap();

        assert_eq!(server.requests().len(), 6);
    }

    /// An explicit negative of the engine ends the wait at once.
    #[test]
    fn restore_wait_fails_at_once_on_an_explicit_negative() {
        let readiness = BackendKind::Strata.spec().readiness.http().unwrap();
        let server = crate::testkit::serve_once(vec![crate::testkit::http_ok(
            r#"{"status":"ok","loaded":false}"#,
        )]);
        let progress = Mutex::new(StartupProgress::new_for_backend(BackendKind::Strata));

        let error = wait_for_cache_restore_ready(Port::from(server.port), readiness, &progress)
            .unwrap_err();

        assert!(
            matches!(
                &error,
                ReadinessError::RestoreNotReady(inner)
                    if matches!(**inner, ReadinessError::BoolFieldMismatch { field: "loaded", .. })
            ),
            "{error:?}"
        );
    }

    fn attached_progress(backend: BackendKind) -> (StartupProgress, TransitionHandle) {
        let transition: TransitionHandle = Arc::new(Mutex::new(TransitionSnapshot {
            generation: 7,
            phase: TransitionPhase::Loading,
            ..TransitionSnapshot::default()
        }));
        let mut progress = StartupProgress::new_for_backend(backend);
        progress.attach_transition(Arc::clone(&transition));
        (progress, transition)
    }

    #[test]
    fn repeated_http_and_log_observations_share_one_restore_claim() {
        let (mut progress, transition) = attached_progress(BackendKind::LlamaCpp);
        progress.observe_line(llama_markers().slots_idle).unwrap();
        assert!(progress.begin_cache_restore());
        let readiness = BackendKind::Strata.spec().readiness.http().unwrap();
        assert!(
            !progress.begin_cache_restore(),
            "HTTP must not duplicate a log restore"
        );
        progress.observe_http_ready(readiness);
        assert!(!progress.is_ready());
        assert_eq!(progress.snapshot().state, StartupState::RestoringCache);
        assert_eq!(
            transition.lock_recover().phase,
            TransitionPhase::RestoringCache
        );
        progress.finish_cache_restore(crate::prompt_cache::PromptCacheOutcome {
            state: CacheState::Failed,
            bytes: 0,
            duration_ms: 12,
            detail: Some("test refusal".into()),
        });
        assert!(
            progress.is_ready(),
            "cache failures must leave a serving model ready"
        );
        assert_eq!(transition.lock_recover().phase, TransitionPhase::Ready);
        assert!(
            !progress.begin_cache_restore(),
            "a failed restore is not retried this launch"
        );

        let (mut progress, transition) = attached_progress(BackendKind::LlamaCpp);
        assert!(progress.begin_cache_restore());
        progress.observe_http_ready(readiness);
        progress.observe_line(llama_markers().slots_idle).unwrap();
        assert!(
            !progress.begin_cache_restore(),
            "logs must not duplicate an HTTP restore"
        );
        assert_eq!(progress.snapshot().state, StartupState::RestoringCache);
        assert_eq!(
            transition.lock_recover().phase,
            TransitionPhase::RestoringCache
        );
    }

    #[test]
    fn the_startup_snapshot_names_each_situation_and_never_an_unknown_word() {
        let state = |progress: &StartupProgress| progress.snapshot().state;
        let mut progress = StartupProgress::new_for_backend(BackendKind::LlamaCpp);
        let mut seen = vec![state(&progress)];
        progress.observe_line(llama_markers().main_loop).unwrap();
        seen.push(state(&progress));
        progress.observe_line(llama_markers().slots_idle).unwrap();
        seen.push(state(&progress));
        assert!(progress.begin_cache_restore());
        seen.push(state(&progress));
        progress.cancel();
        seen.push(state(&progress));

        let mut unavailable = StartupProgress::new_for_backend(BackendKind::Strata);
        let readiness = BackendKind::Strata.spec().readiness.http().unwrap();
        unavailable.observe_http_ready(readiness);
        unavailable.observe_http_unavailable("native engine exited".into());
        seen.push(state(&unavailable));

        let mut late = StartupProgress::new_for_backend(BackendKind::LlamaCpp);
        late.record_readiness_timeout("no marker".into());
        seen.push(state(&late));

        assert_eq!(
            seen,
            [
                StartupState::Starting,
                StartupState::MainLoop,
                StartupState::Ready,
                StartupState::RestoringCache,
                StartupState::Cancelled,
                StartupState::Unavailable,
                StartupState::Failed,
            ]
        );
        assert!(!seen.contains(&StartupState::Unknown));
    }

    #[test]
    fn restore_completion_cannot_override_native_engine_loss() {
        let (mut progress, transition) = attached_progress(BackendKind::Strata);
        let readiness = BackendKind::Strata.spec().readiness.http().unwrap();
        assert!(progress.begin_cache_restore());
        progress.observe_http_ready(readiness);
        progress
            .observe_http_unavailable("native engine exited".into())
            .unwrap();
        progress.finish_cache_restore(crate::prompt_cache::PromptCacheOutcome {
            state: CacheState::Failed,
            bytes: 0,
            duration_ms: 12,
            detail: Some("lost engine".into()),
        });
        assert!(!progress.is_ready());
        assert_eq!(progress.snapshot().state, StartupState::Unavailable);
        assert_eq!(transition.lock_recover().phase, TransitionPhase::Failed);
    }

    /// The Strata fixture's HTTP side of a restore: it takes the slot save, answers the health
    /// checks around the restore, holds the restore until released, and then (when it
    /// `remains_serving`) answers the idle and final health checks too.
    #[cfg(unix)]
    struct RestoreExchange {
        listener: std::net::TcpListener,
        directory: std::path::PathBuf,
        succeeds: bool,
        remains_serving: bool,
        restore_started: std::sync::mpsc::Sender<()>,
        released: std::sync::mpsc::Receiver<()>,
    }

    #[cfg(unix)]
    impl RestoreExchange {
        fn serve(self) {
            let mut actions = vec!["save", "unloaded", "loaded", "restore", "recheck"];
            if self.remains_serving {
                actions.extend(["idle", "final_health"]);
            }
            for expected in actions {
                self.answer(expected);
            }
        }

        fn answer(&self, expected: &str) {
            let (mut socket, _) = self.listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let (request, body) = crate::testkit::read_request_line_and_body(
                &mut std::io::BufReader::new(socket.try_clone().unwrap()),
            );
            let (status, response) = self.reply(expected, &request, &body);
            std::io::Write::write_fmt(
                &mut socket,
                format_args!(
                    "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\n\r\n{response}",
                    response.len()
                ),
            )
            .unwrap();
        }

        fn reply(&self, expected: &str, request: &str, body: &[u8]) -> (u16, &'static str) {
            match expected {
                "save" => {
                    assert!(
                        request.starts_with("POST /slots/0?action=save "),
                        "{request}"
                    );
                    let body: serde_json::Value = serde_json::from_slice(body).unwrap();
                    let file = self.directory.join(body["filename"].as_str().unwrap());
                    std::fs::write(file, [0; 16]).unwrap();
                    (200, r#"{"n_written":16}"#)
                }
                "unloaded" | "loaded" | "recheck" | "final_health" => {
                    assert!(
                        request.starts_with("GET /health "),
                        "health observation expected: {request}"
                    );
                    let loaded = expected == "loaded"
                        || expected == "final_health"
                        || expected == "recheck" && self.remains_serving;
                    (200, health_document(loaded))
                }
                "idle" => {
                    assert!(request.starts_with("GET /status "), "{request}");
                    (200, r#"{"busy":false}"#)
                }
                _ => self.restore_reply(request, body),
            }
        }

        fn restore_reply(&self, request: &str, body: &[u8]) -> (u16, &'static str) {
            assert!(
                request.starts_with("POST /slots/0?action=restore "),
                "{request}"
            );
            let body: serde_json::Value = serde_json::from_slice(body).unwrap();
            assert_eq!(body["filename"], "orchestrator.state");
            self.restore_started.send(()).unwrap();
            self.released.recv_timeout(Duration::from_secs(5)).unwrap();
            if self.succeeds {
                (200, r#"{"n_read":16}"#)
            } else {
                (500, r#"{"error":"restore refused"}"#)
            }
        }
    }

    #[cfg(unix)]
    fn health_document(loaded: bool) -> &'static str {
        if loaded {
            r#"{"status":"ok","loaded":true}"#
        } else {
            r#"{"status":"ok","loaded":false}"#
        }
    }

    /// The next connection on a non-blocking listener; `None`, after a short pause, when none waits.
    #[cfg(unix)]
    fn try_accept(listener: &std::net::TcpListener) -> Option<std::net::TcpStream> {
        match listener.accept() {
            Ok((socket, _)) => Some(socket),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(1));
                None
            }
            Err(error) => panic!("{error}"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn http_restore_checks_live_engine_before_publishing_warm_readiness() {
        use crate::config::PromptCacheSettings;
        use crate::prompt_cache::{prepare, save_launch};
        use std::net::TcpListener;

        // (restore succeeds, engine still serves afterwards). The last row is a restore that
        // works while the engine dies right after: the live check must run whatever the
        // restore reported, or `ready` would be published for a dead engine.
        for (succeeds, remains_serving) in
            [(true, true), (false, true), (false, false), (true, false)]
        {
            let root = TempDir::new("http-restore");
            let directory = root.join("slots");
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let cache = prepare(
                PromptCacheSettings {
                    enabled: true,
                    dir: directory.clone(),
                    timeout: Duration::from_secs(5),
                    max_entries: 1,
                    max_bytes: 1024,
                },
                &crate::testkit::plan_of(&crate::launch::LaunchCommand {
                    program: "/nonexistent/test-strata".into(),
                    args: vec!["--slot-save-path".into(), directory.display().to_string()],
                    env: vec![],
                    model_key: "orchestrator".into(),
                    port: Port::from(port),
                    backend: BackendKind::Strata,
                    backend_label: "strata".into(),
                }),
            );
            let (restore_started, started) = std::sync::mpsc::channel();
            let (release, released) = std::sync::mpsc::channel();
            let exchange = RestoreExchange {
                listener,
                directory: directory.clone(),
                succeeds,
                remains_serving,
                restore_started,
                released,
            };
            let server = std::thread::spawn(move || exchange.serve());
            assert_eq!(save_launch(&cache).state, CacheState::Saved);
            let (progress, transition) = attached_progress(BackendKind::Strata);
            let progress = Arc::new(Mutex::new(progress));
            let events = Arc::new(Mutex::new(EventLog::new(8)));
            let mut readiness = BackendKind::Strata.spec().readiness.http().unwrap();
            readiness.monitor_after_ready = false;
            let watcher = spawn_http_readiness_watcher(
                HttpTarget {
                    port: Port::from(port),
                    readiness,
                },
                LaunchReporter {
                    model: "orchestrator".into(),
                    progress: Arc::clone(&progress),
                    events: Arc::clone(&events),
                    terminal_output: false,
                },
                Some(cache),
            );
            started.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(
                progress.lock_recover().snapshot().state,
                StartupState::RestoringCache
            );
            assert!(!progress.lock_recover().is_ready());
            assert!(!progress.lock_recover().begin_cache_restore());
            assert_eq!(
                transition.lock_recover().phase,
                TransitionPhase::RestoringCache
            );
            release.send(()).unwrap();
            wait_until("the prompt cache restore to finish", PATIENCE, || {
                progress.lock_recover().snapshot().prompt_cache.is_some()
            });
            let snapshot = progress.lock_recover().snapshot();
            assert_eq!(
                snapshot.state,
                if remains_serving {
                    StartupState::Ready
                } else {
                    StartupState::Unavailable
                }
            );
            assert_eq!(progress.lock_recover().is_ready(), remains_serving);
            if !remains_serving {
                progress.lock_recover().observe_http_ready(readiness);
                assert!(
                    !progress.lock_recover().is_ready(),
                    "an unconfirmed restore cannot recover from loaded alone"
                );
            }
            assert_eq!(
                snapshot.prompt_cache.unwrap().state,
                if succeeds {
                    CacheState::Restored
                } else {
                    CacheState::Failed
                }
            );
            assert_eq!(
                transition.lock_recover().phase,
                if remains_serving {
                    TransitionPhase::Ready
                } else {
                    TransitionPhase::Failed
                }
            );
            watcher.cancel();
            watcher.join();
            server.join().unwrap();
        }
    }

    /// The Strata fixture whose restore outlives the client's patience: it takes the save, holds
    /// the restore until released while its wrapper keeps answering health and status (busy
    /// meanwhile), and then answers the restore.
    #[cfg(unix)]
    struct SlowRestore {
        listener: std::net::TcpListener,
        directory: std::path::PathBuf,
        busy: Arc<AtomicBool>,
        stopped: Arc<AtomicBool>,
        busy_seen: std::sync::mpsc::Sender<()>,
        busy_reported: bool,
        released: Option<std::sync::mpsc::Receiver<()>>,
    }

    #[cfg(unix)]
    impl SlowRestore {
        fn serve(mut self) {
            let mut delayed = None;
            while !self.stopped.load(Ordering::SeqCst) {
                delayed = self.accept_one().or(delayed);
            }
            delayed.unwrap().join().unwrap();
        }

        /// Answers the next request, if one is waiting. The restore is not answered here but by
        /// the thread that comes back for it.
        fn accept_one(&mut self) -> Option<std::thread::JoinHandle<()>> {
            let mut socket = try_accept(&self.listener)?;
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let (request, body) = crate::testkit::read_request_line_and_body(
                &mut std::io::BufReader::new(socket.try_clone().unwrap()),
            );
            if request.starts_with("POST /slots/0?action=restore ") {
                // The client times out while the native session operation
                // continues, and this wrapper still answers health requests.
                return Some(self.delay_restore(socket));
            }
            let response = self.reply(&request, &body);
            std::io::Write::write_fmt(
                &mut socket,
                format_args!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{response}",
                    response.len()
                ),
            )
            .unwrap();
            None
        }

        fn reply(&mut self, request: &str, body: &[u8]) -> &'static str {
            if request.starts_with("POST /slots/0?action=save ") {
                let body: serde_json::Value = serde_json::from_slice(body).unwrap();
                let file = self.directory.join(body["filename"].as_str().unwrap());
                std::fs::write(file, [0; 16]).unwrap();
                return r#"{"n_written":16}"#;
            }
            if request.starts_with("GET /health ") {
                return health_document(true);
            }
            assert!(request.starts_with("GET /status "), "{request}");
            if !self.busy.load(Ordering::SeqCst) {
                return r#"{"busy":false}"#;
            }
            if !self.busy_reported {
                self.busy_seen.send(()).unwrap();
                self.busy_reported = true;
            }
            r#"{"busy":true}"#
        }

        /// Answers the restore on `socket` once released, and is busy until then.
        fn delay_restore(
            &mut self,
            mut socket: std::net::TcpStream,
        ) -> std::thread::JoinHandle<()> {
            self.busy.store(true, Ordering::SeqCst);
            let busy = Arc::clone(&self.busy);
            let released = self.released.take().unwrap();
            std::thread::spawn(move || {
                released.recv_timeout(Duration::from_secs(5)).unwrap();
                busy.store(false, Ordering::SeqCst);
                let response = r#"{"n_read":16}"#;
                // best effort: the client that gave up on the restore is not listening
                let _ = std::io::Write::write_fmt(
                    &mut socket,
                    format_args!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{response}",
                        response.len()
                    ),
                );
            })
        }
    }

    #[cfg(unix)]
    #[test]
    fn timed_out_http_restore_stays_pending_until_native_operation_is_idle() {
        use crate::config::PromptCacheSettings;
        use crate::prompt_cache::{prepare, save_launch};
        use std::net::TcpListener;

        for mode in ["complete", "deadline", "cancel"] {
            let root = TempDir::new("async-restore");
            let directory = root.join("slots");
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let cache = prepare(
                PromptCacheSettings {
                    enabled: true,
                    dir: directory.clone(),
                    timeout: Duration::from_millis(100),
                    max_entries: 1,
                    max_bytes: 1024,
                },
                &crate::testkit::plan_of(&crate::launch::LaunchCommand {
                    program: "/nonexistent/test-strata".into(),
                    args: vec!["--slot-save-path".into(), directory.display().to_string()],
                    env: vec![],
                    model_key: "orchestrator".into(),
                    port: Port::from(port),
                    backend: BackendKind::Strata,
                    backend_label: "strata".into(),
                }),
            );
            let busy = Arc::new(AtomicBool::new(false));
            let stopped = Arc::new(AtomicBool::new(false));
            let (busy_seen, seen) = std::sync::mpsc::channel();
            let (release, released) = std::sync::mpsc::channel();
            let slow = SlowRestore {
                listener,
                directory: directory.clone(),
                busy: Arc::clone(&busy),
                stopped: Arc::clone(&stopped),
                busy_seen,
                busy_reported: false,
                released: Some(released),
            };
            let server = std::thread::spawn(move || slow.serve());
            assert_eq!(save_launch(&cache).state, CacheState::Saved);
            let (progress, transition) = attached_progress(BackendKind::Strata);
            let progress = Arc::new(Mutex::new(progress));
            let mut readiness = BackendKind::Strata.spec().readiness.http().unwrap();
            readiness.monitor_after_ready = false;
            readiness.timeout = if mode == "deadline" {
                Duration::from_millis(150)
            } else {
                Duration::from_secs(2)
            };
            let watcher = spawn_http_readiness_watcher(
                HttpTarget {
                    port: Port::from(port),
                    readiness,
                },
                LaunchReporter {
                    model: "orchestrator".into(),
                    progress: Arc::clone(&progress),
                    events: Arc::new(Mutex::new(EventLog::new(8))),
                    terminal_output: false,
                },
                Some(cache),
            );
            seen.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(busy.load(Ordering::SeqCst));
            assert_eq!(
                progress.lock_recover().snapshot().state,
                StartupState::RestoringCache
            );
            assert_eq!(
                transition.lock_recover().phase,
                TransitionPhase::RestoringCache
            );
            assert!(!progress.lock_recover().is_ready());
            if mode == "complete" {
                release.send(()).unwrap();
            }
            if mode == "cancel" {
                progress.lock_recover().cancel();
            }
            wait_until("the prompt cache restore to finish", PATIENCE, || {
                progress.lock_recover().snapshot().prompt_cache.is_some()
            });
            let snapshot = progress.lock_recover().snapshot();
            assert_eq!(
                snapshot.prompt_cache.unwrap().state,
                CacheState::Failed,
                "retain the HTTP timeout as evidence"
            );
            assert_eq!(
                snapshot.state,
                match mode {
                    "complete" => StartupState::Ready,
                    "deadline" => StartupState::Unavailable,
                    _ => StartupState::Cancelled,
                }
            );
            assert_eq!(progress.lock_recover().is_ready(), mode == "complete");
            if mode != "complete" {
                release.send(()).unwrap();
                progress.lock_recover().observe_http_ready(readiness);
                assert!(!progress.lock_recover().is_ready());
            }
            watcher.cancel();
            watcher.join();
            stopped.store(true, Ordering::SeqCst);
            server.join().unwrap();
        }
    }

    #[test]
    fn dropping_a_watcher_without_cancel_ends_its_thread() {
        let mut readiness = BackendKind::Vllm.spec().readiness.http().unwrap();
        readiness.timeout = Duration::from_secs(600);
        let progress = Arc::new(Mutex::new(StartupProgress::new_for_backend(
            BackendKind::Vllm,
        )));
        let mut watcher = spawn_http_readiness_watcher(
            HttpTarget {
                port: Port::from(0),
                readiness,
            },
            LaunchReporter {
                model: "drop-test".to_string(),
                progress,
                events: Arc::new(Mutex::new(EventLog::new(8))),
                terminal_output: false,
            },
            None,
        );
        let handle = watcher.handle.take().unwrap();
        drop(watcher);
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = handle.join();
            let _ = done.send(());
        });
        finished
            .recv_timeout(Duration::from_secs(5))
            .expect("the probe thread ends once its watcher is dropped");
    }

    #[test]
    fn pinned_llama_server_listening_marks_the_launch_ready() {
        let mut progress = StartupProgress::new_for_backend(BackendKind::LlamaCpp);
        let elapsed = Duration::from_millis(874);
        assert!(
            progress
                .observe_line_at("I srv  server_run_i: model loaded", elapsed)
                .is_none()
        );
        let line = "0.00.874.786 I srv  server_on_li: listening on http://127.0.0.1:18081";
        assert_eq!(
            progress.observe_line_at(line, elapsed).as_deref(),
            Some("startup_marker=ready elapsed_ms=874")
        );
        assert!(progress.is_ready());
    }

    #[test]
    fn late_ready_marker_wins_over_the_readiness_deadline() {
        let (mut progress, transition) = attached_progress(BackendKind::LlamaCpp);
        progress.record_readiness_timeout(
            "readiness timed out after 20 ms: no readiness marker received".to_string(),
        );
        assert_eq!(progress.snapshot().state, StartupState::Failed);
        assert_eq!(transition.lock_recover().phase, TransitionPhase::Failed);

        let event = progress.observe_line_at(llama_markers().slots_idle, Duration::from_millis(40));

        assert!(
            event
                .as_deref()
                .is_some_and(|event| event.contains("startup_marker=ready")),
            "a backend that keeps loading past the deadline is still the backend that serves: {event:?}"
        );
        assert!(progress.is_ready());
        let snapshot = progress.snapshot();
        assert_eq!(snapshot.state, StartupState::Ready);
        assert!(snapshot.deadline_exceeded);
        assert!(snapshot.last_error.unwrap().contains("timed out"));
        // The supervisor's log watcher publishes the phase once it knows whether
        // a restore is claimed; the failed phase must not be sticky by then.
        progress.publish(TransitionPhase::Ready, None);
        let transition = transition.lock_recover();
        assert_eq!(transition.phase, TransitionPhase::Ready);
        assert_eq!(transition.error, None);
    }

    #[test]
    fn a_stopped_launch_no_longer_reports_a_missed_deadline() {
        let (mut progress, _transition) = attached_progress(BackendKind::Vllm);
        progress.record_readiness_timeout(
            "readiness timed out after 30000 ms: connection refused".to_string(),
        );
        let missed = progress.snapshot();
        assert_eq!(missed.state, StartupState::Failed);
        assert!(missed.deadline_exceeded);

        // The model is stopped, crashes or is lent: nothing is loading, so nothing is late.
        progress.cancel();
        let stopped = progress.snapshot();
        assert_eq!(stopped.state, StartupState::Cancelled);
        assert!(!stopped.deadline_exceeded);
        // The reason it missed stays readable for whoever looks at what went wrong.
        assert!(stopped.last_error.unwrap().contains("timed out"));
    }

    #[test]
    fn late_http_ready_wins_over_the_readiness_deadline() {
        let (mut progress, transition) = attached_progress(BackendKind::Vllm);
        progress.record_readiness_timeout(
            "readiness timed out after 30000 ms: connection refused".to_string(),
        );
        assert!(!progress.is_ready());

        let event = progress.observe_backend_ready_at(BackendKind::Vllm, Duration::from_secs(40));

        assert!(event.is_some());
        assert!(progress.is_ready());
        assert_eq!(progress.snapshot().state, StartupState::Ready);
        assert!(progress.snapshot().deadline_exceeded);
        assert_eq!(transition.lock_recover().phase, TransitionPhase::Ready);
    }

    #[test]
    fn http_poll_keeps_probing_after_the_deadline() {
        let mut readiness = BackendKind::Vllm.spec().readiness.http().unwrap();
        readiness.timeout = Duration::from_secs(30);
        let elapsed = std::cell::Cell::new(Duration::ZERO);
        let cancelled = AtomicBool::new(false);

        let ready = run_http_readiness_poll(
            readiness,
            &cancelled,
            || elapsed.get() > Duration::from_secs(45),
            |interval| {
                elapsed.set(elapsed.get() + interval);
                false
            },
            || elapsed.get(),
        );

        assert!(ready, "the watcher must keep observing until cancelled");
        assert!(elapsed.get() > readiness.timeout);
    }
}
