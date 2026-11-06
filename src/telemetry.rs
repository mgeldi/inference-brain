//! The daemon's event log and request history, and what the consumers of a backend's
//! telemetry share: the decoded view of a published `telemetry` value, following the launch
//! it belongs to. The set of request IDs the consumers keep as runs lives in [`ids`], and the
//! bodies of `/events` and `/requests` in [`wire`].
//!
//! Leaf module: it depends on `clock`, `units` and `preflight_facts` only.

use crate::preflight_facts::PreflightFacts;
use crate::units::{Generation, Pid};
pub(crate) use events::{EventKind, EventSeverity};
pub(crate) use ids::IdRanges;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use wire::{EventDto, EventLineDto, EventsDto, RequestDto, RequestsDto, to_json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EventRecord {
    pub kind: EventKind,
    pub severity: EventSeverity,
    pub message: String,
    pub model: Option<String>,
    pub pid: Option<Pid>,
    pub duration_ms: Option<u128>,
    /// The figures behind a `preflight_warning`: the same object the switch reply carries
    /// (`preflight_facts`, `protocol::preflight`). Every other event has none, and then the
    /// events document writes no such key.
    pub preflight_facts: Option<PreflightFacts>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StoredEvent {
    id: u64,
    timestamp_ms: u64,
    event: EventRecord,
}

impl StoredEvent {
    fn dto(&self) -> EventDto<'_> {
        EventDto {
            id: self.id,
            timestamp_ms: self.timestamp_ms,
            kind: self.event.kind.as_str(),
            severity: self.event.severity.as_str(),
            message: &self.event.message,
            model: self.event.model.as_deref(),
            pid: self.event.pid,
            duration_ms: self.event.duration_ms.map(crate::clock::saturating_ms),
            preflight_facts: self.event.preflight_facts.as_ref(),
        }
    }

    fn stream_line(&self) -> String {
        let line = EventLineDto {
            r#type: "event",
            event: self.dto(),
        };
        format!("{}\n", to_json(&line))
    }
}

#[derive(Debug)]
struct EventSubscriber {
    sender: SyncSender<String>,
    alive: Arc<AtomicBool>,
}

/// Dropping an idle stream must release its registration even if no more
/// events arrive. The next subscription can then prune it without sending.
#[derive(Debug)]
pub(crate) struct EventSubscription {
    receiver: Receiver<String>,
    alive: Arc<AtomicBool>,
}

impl std::ops::Deref for EventSubscription {
    type Target = Receiver<String>;

    fn deref(&self) -> &Self::Target {
        &self.receiver
    }
}

impl Drop for EventSubscription {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
    }
}

#[derive(Debug)]
pub(crate) struct EventLog {
    max_len: usize,
    next_id: u64,
    events: VecDeque<StoredEvent>,
    subscribers: Vec<EventSubscriber>,
}

impl EventLog {
    pub(crate) fn new(max_len: usize) -> Self {
        Self {
            max_len,
            next_id: 1,
            events: VecDeque::new(),
            subscribers: Vec::new(),
        }
    }

    pub(crate) fn record(&mut self, event: EventRecord) {
        let stored = StoredEvent {
            id: self.next_id,
            timestamp_ms: crate::clock::unix_ms(),
            event,
        };
        let stream_line = stored.stream_line();
        self.next_id += 1;
        self.events.push_back(stored);
        while self.events.len() > self.max_len {
            self.events.pop_front();
        }
        self.subscribers.retain(|subscriber| {
            subscriber.alive.load(Ordering::Acquire)
                && subscriber.sender.try_send(stream_line.clone()).is_ok()
        });
    }

    pub(crate) fn subscribe(&mut self) -> EventSubscription {
        self.subscribers
            .retain(|subscriber| subscriber.alive.load(Ordering::Acquire));
        let (tx, rx) = mpsc::sync_channel(256);
        let alive = Arc::new(AtomicBool::new(true));
        self.subscribers.push(EventSubscriber {
            sender: tx,
            alive: Arc::clone(&alive),
        });
        EventSubscription {
            receiver: rx,
            alive,
        }
    }

    /// Drop all subscriber senders so blocked stream readers see end-of-channel.
    pub(crate) fn disconnect_subscribers(&mut self) {
        self.subscribers.clear();
    }

    /// The log as its body type: every event, newest last, borrowing the text the log holds.
    pub(crate) fn dto(&self) -> EventsDto<'_> {
        EventsDto {
            events: self.events.iter().map(StoredEvent::dto).collect(),
        }
    }

    pub(crate) fn json(&self) -> String {
        to_json(&self.dto())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StoredRequest {
    id: u64,
    timestamp_ms: u64,
    method: String,
    path: String,
    status: u16,
    duration_ms: u128,
}

#[derive(Debug)]
pub(crate) struct RequestHistory {
    max_len: usize,
    next_id: u64,
    requests: VecDeque<StoredRequest>,
}

impl RequestHistory {
    pub(crate) fn new(max_len: usize) -> Self {
        Self {
            max_len,
            next_id: 1,
            requests: VecDeque::new(),
        }
    }

    pub(crate) fn record(&mut self, method: &str, path: &str, status: u16, duration_ms: u128) {
        self.requests.push_back(StoredRequest {
            id: self.next_id,
            timestamp_ms: crate::clock::unix_ms(),
            method: method.to_string(),
            path: path.to_string(),
            status,
            duration_ms,
        });
        self.next_id += 1;
        while self.requests.len() > self.max_len {
            self.requests.pop_front();
        }
    }

    pub(crate) fn json(&self) -> String {
        let requests = self
            .requests
            .iter()
            .map(|request| RequestDto {
                id: request.id,
                timestamp_ms: request.timestamp_ms,
                method: &request.method,
                path: &request.path,
                status: request.status,
                duration_ms: crate::clock::saturating_ms(request.duration_ms),
            })
            .collect();
        to_json(&RequestsDto { requests })
    }
}

/// State that belongs to one launch of the model process: the samples of the telemetry ring and
/// the readings of the active-energy meter. A launch's counters start from zero again, so what
/// was kept for another launch says nothing about this one.
pub(crate) trait PerLaunch: Sized {
    /// The launch the state belongs to; `None` before one and after the model stopped.
    fn generation(&self) -> Option<Generation>;

    /// State with nothing kept, for `generation`.
    fn restart(generation: Option<Generation>) -> Self;

    /// Drops everything kept for any other launch than `generation`: a stopped model (`None`)
    /// has nothing to keep either.
    fn follow(&mut self, generation: Option<Generation>) {
        if self.generation() != generation {
            *self = Self::restart(generation);
        }
    }
}

/// The backend's running counters, as `telemetry.totals` reports them. A counter it does not
/// report is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Totals {
    pub evaluated: Option<u64>,
    pub generated: Option<u64>,
    pub prompt_s: Option<f64>,
    pub decode_s: Option<f64>,
}

/// Speeds seen at one observation, in tokens per second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Live {
    pub prompt_tps: Option<f64>,
    pub decode_tps: Option<f64>,
}

impl Live {
    /// Each speed of `self`, or the one of `other` where `self` has none.
    pub(crate) fn or(self, other: Self) -> Self {
        Self {
            prompt_tps: self.prompt_tps.or(other.prompt_tps),
            decode_tps: self.decode_tps.or(other.decode_tps),
        }
    }
}

/// What a reporting backend said at one observation: its counters and its live speeds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TelemetrySample {
    pub totals: Totals,
    pub live: Live,
}

/// Reads the counters and the live speeds out of a published `telemetry`, while its backend is
/// reporting; `None` when it is not (`available` is anything but `true`). A stale snapshot
/// repeats old counters and describes a moment that has passed: it is reporting, and says
/// nothing. A counter or speed of the wrong kind is unknown, not zero.
///
/// The finished requests (`recent_requests`) are not part of it. Whether their windows count
/// does not depend on `available`: a backend whose own telemetry is unavailable still lists the
/// requests its slots showed. `active_energy::Window::from_telemetry` reads them.
pub(crate) fn decode(telemetry: &Value) -> Option<TelemetrySample> {
    if telemetry["available"].as_bool() != Some(true) {
        return None;
    }
    if telemetry["stale"].as_bool() == Some(true) {
        return Some(TelemetrySample::default());
    }
    let totals = &telemetry["totals"];
    let current = &telemetry["current"];
    Some(TelemetrySample {
        totals: Totals {
            evaluated: totals["evaluated_prompt_tokens"].as_u64(),
            generated: totals["generated_tokens"].as_u64(),
            prompt_s: totals["prompt_seconds"].as_f64(),
            decode_s: totals["decode_seconds"].as_f64(),
        },
        live: Live {
            prompt_tps: current["prompt_tps"].as_f64(),
            decode_tps: current["decode_tps"].as_f64(),
        },
    })
}

mod events;
#[cfg(test)]
mod events_tests;
mod ids;
#[cfg(test)]
mod shared_tests;
pub(crate) mod wire;
#[cfg(test)]
mod wire_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_subscriptions_are_pruned_without_waiting_for_an_event() {
        let mut log = EventLog::new(2);
        let healthy = log.subscribe();
        for _ in 0..1000 {
            let transient = log.subscribe();
            assert_eq!(log.subscribers.len(), 2);
            drop(transient);
        }
        let replacement = log.subscribe();
        assert_eq!(log.subscribers.len(), 2);
        log.record(EventRecord {
            kind: EventKind::ModelStarted,
            severity: EventSeverity::Info,
            message: "live subscriptions survive pruning".into(),
            model: None,
            pid: None,
            duration_ms: None,
            preflight_facts: None,
        });
        assert!(healthy.try_recv().is_ok());
        assert!(replacement.try_recv().is_ok());
    }

    #[test]
    fn stalled_subscriber_is_disconnected_without_blocking_recording() {
        let mut log = EventLog::new(2);
        let stalled = log.subscribe();
        let healthy = log.subscribe();
        for _ in 0..1025 {
            log.record(EventRecord {
                kind: EventKind::ModelStarted,
                severity: EventSeverity::Info,
                message: "event".into(),
                model: None,
                pid: None,
                duration_ms: None,
                preflight_facts: None,
            });
            healthy.recv_timeout(crate::testkit::PATIENCE).unwrap();
        }
        let buffered = stalled.try_iter().count();
        assert!(buffered <= 1024, "subscriber queue grew to {buffered}");
        assert!(matches!(
            stalled.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
        assert_eq!(log.subscribers.len(), 1);
        drop(healthy);
        log.record(EventRecord {
            kind: EventKind::ModelStarted,
            severity: EventSeverity::Info,
            message: "event".into(),
            model: None,
            pid: None,
            duration_ms: None,
            preflight_facts: None,
        });
        assert!(log.subscribers.is_empty());
    }

    #[test]
    fn event_log_keeps_latest_entries_as_json() {
        let mut events = EventLog::new(2);

        events.record(EventRecord {
            kind: EventKind::StartupMarker,
            severity: EventSeverity::Info,
            message: "old event".to_string(),
            model: Some("qwen-old".to_string()),
            pid: Some(Pid::from(1)),
            duration_ms: Some(10),
            preflight_facts: None,
        });
        events.record(EventRecord {
            kind: EventKind::BackendReady,
            severity: EventSeverity::Info,
            message: "main loop".to_string(),
            model: Some("qwen".to_string()),
            pid: Some(Pid::from(2)),
            duration_ms: Some(20),
            preflight_facts: None,
        });
        events.record(EventRecord {
            kind: EventKind::ModelExitedUnexpected,
            severity: EventSeverity::Error,
            message: "bad \"exit\"".to_string(),
            model: None,
            pid: None,
            duration_ms: None,
            preflight_facts: None,
        });

        let json = events.json();

        assert!(!json.contains("old event"));
        assert!(json.contains("\"kind\":\"backend_ready\""));
        assert!(json.contains("\"message\":\"bad \\\"exit\\\"\""));
        assert!(json.contains("\"duration_ms\":20"));
    }

    #[test]
    fn request_history_records_endpoint_calls() {
        let mut history = RequestHistory::new(4);

        history.record("POST", "/switch", 200, 37);

        let json = history.json();
        assert!(json.contains("\"method\":\"POST\""));
        assert!(json.contains("\"path\":\"/switch\""));
        assert!(json.contains("\"status\":200"));
        assert!(json.contains("\"duration_ms\":37"));
    }

    #[test]
    fn event_json_escapes_control_characters() {
        let mut events = EventLog::new(2);
        events.record(EventRecord {
            kind: EventKind::ModelExitedUnexpected,
            severity: EventSeverity::Error,
            message: "null\u{0000}bell\u{0007}unit\u{001f}".to_string(),
            model: None,
            pid: None,
            duration_ms: None,
            preflight_facts: None,
        });

        let json = events.json();

        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            parsed["events"][0]["message"],
            "null\u{0000}bell\u{0007}unit\u{001f}"
        );
    }

    #[test]
    fn event_log_disconnect_unblocks_subscribers() {
        let mut events = EventLog::new(4);
        let rx = events.subscribe();

        events.disconnect_subscribers();

        assert!(matches!(
            rx.recv_timeout(std::time::Duration::from_millis(100)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn event_log_subscriber_receives_future_records_as_ndjson() {
        let mut events = EventLog::new(4);
        let rx = events.subscribe();

        events.record(EventRecord {
            kind: EventKind::ModelStarted,
            severity: EventSeverity::Info,
            message: "started".to_string(),
            model: Some("qwen".to_string()),
            pid: Some(Pid::from(42)),
            duration_ms: None,
            preflight_facts: None,
        });

        let line = rx.recv_timeout(crate::testkit::PATIENCE).unwrap();
        assert!(line.ends_with('\n'));
        assert!(line.contains("\"type\":\"event\""));
        assert!(line.contains("\"kind\":\"model_started\""));
        assert!(line.contains("\"model\":\"qwen\""));
    }
}
