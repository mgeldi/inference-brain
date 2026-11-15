//! What the gateway tells the event log about its clients: a connection it refused and an upload
//! the client walked away from.
//!
//! Both are caused by whoever can reach the port, so neither may fill the log. A kind of notice
//! is let through at most once per interval, however often it happens; the first one of an
//! interval is the one that says it started. [`ReportThrottle`] is that gate, and [`FailureKind`]
//! the identity of an accept failure it gates on: the accept loop reports through the same kind
//! of throttle the client notices use, so the two cannot drift apart.
//!
//! [`Notices::say_once`] is the third door, for a thing that is said once for each distinct name
//! a client sent and never again: the set of names it has said is bounded.
//!
//! [`Notices::record`] is the way out of the gate, for a fault of the deployment and not of a
//! client: every occurrence of one is worth reading, and no client can make it happen.
//! [`record_gateway_event`] is the one door both of them write through: the gateway's record in
//! the daemon's event log, of a kind, a severity and a message, with nothing of the launch behind it.

use super::ACCEPT_REPORT_INTERVAL;
use super::routing::echoed;
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventLog, EventRecord, EventSeverity};
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The gateway's one door to the daemon's event log. `events` is that log, shared by weak
/// reference from the gateway; the lock is a leaf, taken for the record and released by the
/// statement, and it is never taken while another of the gateway's leaves is held.
pub(super) fn record_gateway_event(
    events: &Mutex<EventLog>,
    kind: EventKind,
    severity: EventSeverity,
    message: String,
) {
    record_event(events, None, kind, severity, message);
}

/// [`record_gateway_event`] for an event about one model, whose key it carries.
fn record_event(
    events: &Mutex<EventLog>,
    model: Option<String>,
    kind: EventKind,
    severity: EventSeverity,
    message: String,
) {
    events.lock_recover().record(EventRecord {
        kind,
        severity,
        message,
        model,
        pid: None,
        duration_ms: None,
        preflight_facts: None,
    });
}

/// The identity of an accept failure for reporting. The OS error number tells `EMFILE` from
/// `ENFILE`, which `io::ErrorKind` folds into one category.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum FailureKind {
    Os(i32),
    Other(io::ErrorKind),
}

impl FailureKind {
    pub(super) fn of(error: &io::Error) -> Self {
        error
            .raw_os_error()
            .map_or_else(|| Self::Other(error.kind()), Self::Os)
    }
}

/// Lets each kind of report through at most once per interval.
pub(super) struct ReportThrottle<K> {
    interval: Duration,
    last: HashMap<K, Instant>,
}

impl<K: std::hash::Hash + Eq> ReportThrottle<K> {
    pub(super) fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: HashMap::new(),
        }
    }
    pub(super) fn admit(&mut self, kind: K, now: Instant) -> bool {
        let recent = self
            .last
            .get(&kind)
            .is_some_and(|last| now.saturating_duration_since(*last) < self.interval);
        if !recent {
            self.last.insert(kind, now);
        }
        !recent
    }
}

/// How many distinct names [`Notices::say_once`] keeps. A name past the bound is not said: the
/// names a client sends are its own, and the set that remembers them must not grow with them.
const NAMES_SAID_MAX: usize = 64;

/// The event log of the daemon, behind a limit on how often each kind of notice reaches it. The
/// throttle and the set of names said are leaf locks, released before the log's.
pub(super) struct Notices {
    events: Arc<Mutex<EventLog>>,
    throttle: Mutex<ReportThrottle<EventKind>>,
    /// The names [`Self::say_once`] has said, each cut as a refusal cuts a client's text.
    said: Mutex<HashSet<String>>,
}

impl Notices {
    pub(super) fn new(events: Arc<Mutex<EventLog>>) -> Self {
        Self {
            events,
            throttle: Mutex::new(ReportThrottle::new(ACCEPT_REPORT_INTERVAL)),
            said: Mutex::new(HashSet::new()),
        }
    }

    /// Records the notice unless one of its kind was recorded within the interval.
    pub(super) fn report(&self, kind: EventKind, severity: EventSeverity, message: String) {
        let admitted = self.throttle.lock_recover().admit(kind, Instant::now());
        if admitted {
            record_gateway_event(&self.events, kind, severity, message);
        }
    }

    /// [`Self::report`] for a notice about one model: the event carries the model's key.
    pub(super) fn report_about(
        &self,
        model: &str,
        kind: EventKind,
        severity: EventSeverity,
        message: String,
    ) {
        let admitted = self.throttle.lock_recover().admit(kind, Instant::now());
        if admitted {
            record_event(
                &self.events,
                Some(model.to_owned()),
                kind,
                severity,
                message,
            );
        }
    }

    /// Records the event the first time `name` is said, and never again for that name: the third
    /// door of the log, for a thing that is true of every request that carries the name and is
    /// worth reading once. The identity of a name is its cut ([`echoed`]), which `message` is
    /// given to write the event with; at most [`NAMES_SAID_MAX`] names are kept, and a name past
    /// the bound is not said.
    pub(super) fn say_once(
        &self,
        name: &str,
        kind: EventKind,
        severity: EventSeverity,
        message: impl FnOnce(&str) -> String,
    ) {
        let cut = echoed(name);
        let first = {
            let mut said = self.said.lock_recover();
            said.len() < NAMES_SAID_MAX && said.insert(cut.clone())
        };
        if first {
            record_gateway_event(&self.events, kind, severity, message(&cut));
        }
    }

    /// Records the event, past the gate: for a fault whose every occurrence is worth reading, and
    /// whose message the gateway keeps short (a value the client sent is echoed cut, never whole).
    /// A kind can reach both doors: the routed-request kind is gated where it is a notice of each
    /// request, and ungated where it is a fault — an answer that names a model other than the one
    /// the port routed to is worth reading every time it happens, and the event log's own cap
    /// bounds how many of them the gateway keeps.
    pub(super) fn record(&self, kind: EventKind, severity: EventSeverity, message: String) {
        record_gateway_event(&self.events, kind, severity, message);
    }
}
