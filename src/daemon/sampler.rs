//! Backend sampling for the daemon: slots, runtime and telemetry reads, and the background
//! collector that keeps the performance history fed while no client is connected.

use crate::backend_http::fetch_body;
#[cfg(all(test, unix))]
use crate::backends::current_slots_path;
#[cfg(all(test, unix))]
use crate::control_error::error_json;
use crate::performance::{
    self, HTTP_BUSY_POLL_INTERVAL, PerformanceError, PerformanceObservationStart,
};
use crate::platform::stdio::error_line;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(all(test, unix))]
pub(super) fn slots_response(supervisor: &Arc<Mutex<Supervisor>>) -> (u16, String) {
    let (port, backend) = {
        let supervisor = supervisor.lock_recover();
        (supervisor.current_port(), supervisor.current_backend())
    };
    let path = current_slots_path(backend);
    // A backend without a slots endpoint has no slots; no backend at all is no model.
    if backend.is_some() && path.is_none() {
        return (200, "[]".to_string());
    }
    let (Some(port), Some(path)) = (port, path) else {
        return (
            503,
            "{\"ok\":false,\"error\":\"model is not running\"}".to_string(),
        );
    };
    match fetch_body(port, path) {
        Ok(body) => (200, body),
        Err(error) => error_json(502, &format!("slots proxy: {error}")),
    }
}

#[cfg(all(test, unix))]
pub(super) fn runtime_response(supervisor: &Arc<Mutex<Supervisor>>) -> (u16, String) {
    let target = {
        let mut supervisor = supervisor.lock_recover();
        let backend = supervisor.current_backend();
        if backend.is_some() && current_slots_path(backend).is_none() {
            return (200, supervisor.runtime_json("[]", None));
        }
        let Some(target) = supervisor.begin_runtime_observation() else {
            return (
                200,
                supervisor.runtime_json("[]", Some("model is not running")),
            );
        };
        target
    };
    let path = current_slots_path(Some(target.backend))
        .expect("runtime observation targets only backends with slots support");
    let (slots, slots_error) = match fetch_body(target.port, path) {
        Ok(body) => (body, None),
        Err(error) => ("[]".to_string(), Some(format!("slots proxy: {error}"))),
    };
    let body = supervisor.lock_recover().complete_runtime_observation(
        &target,
        &slots,
        slots_error.as_deref(),
    );
    (200, body)
}

#[cfg(all(test, unix))]
pub(super) fn telemetry_response(supervisor: &Arc<Mutex<Supervisor>>) -> (u16, String) {
    let snapshot = observe_performance(supervisor);
    (
        200,
        serde_json::to_string(&snapshot)
            .expect("normalized performance snapshots always serialize"),
    )
}

pub(super) fn observe_performance(
    supervisor: &Arc<Mutex<Supervisor>>,
) -> performance::PerformanceSnapshot {
    let observation = supervisor.lock_recover().begin_performance_observation();
    match observation {
        PerformanceObservationStart::Ready(snapshot) => *snapshot,
        PerformanceObservationStart::Observe(request) => {
            let observation = request.observe(|port, path| {
                fetch_body(port, path).map_err(|error| PerformanceError::FetchFailed {
                    path: path.to_owned(),
                    error: error.to_string(),
                })
            });
            supervisor
                .lock_recover()
                .complete_performance_observation(observation)
        }
    }
}

/// Reports a failed history save once per distinct message, and forgets the failure when a
/// save succeeds.
pub(super) fn report_history_flush<T, E: std::fmt::Display>(
    flushed: Result<T, E>,
    last_save_error: &mut Option<String>,
) {
    match flushed {
        Err(error) => {
            let message = error.to_string();
            if last_save_error.as_ref() != Some(&message) {
                error_line!("[inference-brain] model history save failed: {message}");
                *last_save_error = Some(message);
            }
        }
        Ok(_) => *last_save_error = None,
    }
}

pub(super) fn spawn_performance_collector(
    supervisor: Arc<Mutex<Supervisor>>,
    shutdown: Arc<AtomicBool>,
    interval: Duration,
) -> JoinHandle<()> {
    let history = supervisor.lock_recover().performance.model_history();
    thread::spawn(move || {
        let mut next_sample = Instant::now();
        let mut sampled_at = next_sample;
        let mut last_save_error = None;
        while !shutdown.load(Ordering::SeqCst) {
            // A request that came in since the last poll does not wait for the idle pace.
            if next_sample > sampled_at + HTTP_BUSY_POLL_INTERVAL
                && supervisor.lock_recover().has_open_request()
            {
                next_sample = sampled_at + HTTP_BUSY_POLL_INTERVAL;
            }
            if Instant::now() >= next_sample {
                let snapshot = observe_performance(&supervisor);
                sampled_at = Instant::now();
                next_sample = sampled_at + snapshot.next_poll_interval(interval);
            }
            report_history_flush(
                history.flush_if_due(crate::clock::unix_ms()),
                &mut last_save_error,
            );
            // Wake for the next poll, and now and then to flush history and see a shutdown.
            let until_next_sample = next_sample.saturating_duration_since(Instant::now());
            thread::park_timeout(
                until_next_sample
                    .min(Duration::from_millis(200))
                    .max(Duration::from_millis(5)),
            );
        }
    })
}
