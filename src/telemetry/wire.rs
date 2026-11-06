//! The bodies of `GET /events` and `GET /requests`, and the line the event stream sends for one
//! event: the daemon's event log and its history of control-API requests, newest last.
//!
//! These are wire types, but they are defined here and not in `protocol` with the others: the
//! log and the history build them, `telemetry` is a foundation module (L0), and `protocol` sits
//! above it. The types borrow the text of the records they describe.
use crate::preflight_facts::PreflightFacts;
use crate::units::Pid;
use serde::Serialize;

/// A body as JSON text.
#[allow(clippy::expect_used)] // INVARIANT: a derived `Serialize` over plain data cannot fail
pub(super) fn to_json<T: Serialize>(body: &T) -> String {
    serde_json::to_string(body).expect("a telemetry body serializes")
}

/// The `/events` document.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct EventsDto<'a> {
    pub events: Vec<EventDto<'a>>,
}

/// One event: what happened (`kind`, one of the words of `EventKind`), how serious it was
/// (`severity`) and, when the event is about a launch, the model, its process and how long
/// the step took. A `preflight_warning` also carries the figures the sentence was written from,
/// as the `preflight_facts` object of the switch reply; no other event has that key.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct EventDto<'a> {
    pub id: u64,
    pub timestamp_ms: u64,
    pub kind: &'static str,
    pub severity: &'static str,
    pub message: &'a str,
    pub model: Option<&'a str>,
    pub pid: Option<Pid>,
    pub duration_ms: Option<u64>,
    /// The finding's figures, written exactly as the reply's `preflight_facts` object: the same
    /// type, the same keys, and a figure the host did not report stays out of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preflight_facts: Option<&'a PreflightFacts>,
}

/// One line of the event stream: an event, tagged with the word `event`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct EventLineDto<'a> {
    pub r#type: &'static str,
    pub event: EventDto<'a>,
}

/// The `/requests` document.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct RequestsDto<'a> {
    pub requests: Vec<RequestDto<'a>>,
}

/// One request the control API answered.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct RequestDto<'a> {
    pub id: u64,
    pub timestamp_ms: u64,
    pub method: &'a str,
    pub path: &'a str,
    pub status: u16,
    pub duration_ms: u64,
}
