//! The control API's contract: the bodies its routes take, the error they answer with, and the
//! one client every consumer of the control socket goes through.
//!
//! [`requests`] parses a request body once into a type that the daemon and the clients share,
//! [`status`] and [`models`] are the bodies of `GET /status` and `GET /models`, built by the
//! daemon and read by every client, [`gpu`], [`host`], [`logs`] and [`runtime`] are the bodies of
//! `GET /gpu`, `/host`, `/logs` and `/runtime`, [`request_telemetry`] the `request_telemetry` key of
//! `GET /status` (the bodies of `/events` and `/requests` are in
//! `telemetry::wire`, which this layer sits above), [`warnings`] reads what a status warns of,
//! [`error`] holds the refusal JSON and the client's error, [`preflight`] is the typed
//! `preflight_facts` object a switch reply carries when the memory preflight had something to
//! say, [`gateway`] names the `code` words of
//! the refusals of the public inference port, [`role_usage`] is the body of `GET /gateway/usage`
//! (what the port counted of the current local day, per name it routed, and its routed switches,
//! T-09L), [`energy`] the energy ledger's history, tariff and priced rates, and
//! [`client::ControlClient`] makes
//! the calls (over `http_lite`, with the headers the daemon reads).
//!
//! It depends on `http_lite` and on nothing above it, so the daemon side (`control_protocol`)
//! and every client share it.

pub(crate) mod chat;
pub(crate) mod client;
pub(crate) mod context_probe;
pub(crate) mod dashboard;
pub(crate) mod de;
pub(crate) mod energy;
pub(crate) mod error;
pub(crate) mod gateway;
pub(crate) mod gpu;
pub(crate) mod hibernation;
pub(crate) mod history;
pub(crate) mod host;
pub(crate) mod logs;
pub(crate) mod models;
pub(crate) mod preflight;
pub(crate) mod request_telemetry;
pub(crate) mod requests;
pub(crate) mod role_usage;
pub(crate) mod routing;
pub(crate) mod runtime;
pub(crate) mod stats;
pub(crate) mod status;
pub(crate) mod telemetry;
pub(crate) mod warnings;

#[cfg(all(test, unix))]
mod client_peer_tests;
#[cfg(all(test, unix))]
mod client_tests;
#[cfg(test)]
mod dto_tests;
#[cfg(test)]
mod energy_tests;
#[cfg(test)]
mod hibernation_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod loading_tests;
#[cfg(test)]
mod mode_probe_tests;
#[cfg(test)]
mod preflight_tests;
#[cfg(test)]
mod runtime_tests;
#[cfg(all(test, unix))]
mod wire_tests;

/// The header a client names itself with. The daemon keeps the requests of a poll tagged here
/// out of its request history, so a front end that asks every second does not crowd out what a
/// person did.
pub(crate) const CLIENT_HEADER: &str = "X-Inference-Brain-Client";
/// The tag of the terminal UI's background polls.
pub(crate) const TUI_POLL_TAG: &str = "tui-poll";
/// The tag of the desktop shell's one poller.
pub(crate) const GUI_POLL_TAG: &str = "gui-poll";
/// Every tag whose polls the daemon answers and leaves out of the request history. A new front
/// end adds its tag here; a value that is not one of these is recorded like no header.
pub(crate) const POLL_TAGS: &[&str] = &[TUI_POLL_TAG, GUI_POLL_TAG];

/// Whether a request's client tag marks it as a poll of a front end.
pub(crate) fn is_poll_tag(header: Option<&str>) -> bool {
    header.is_some_and(|tag| POLL_TAGS.contains(&tag))
}

/// Body of the 503 the daemon's accept loop returns beyond its connection cap.
pub(crate) const CAPACITY_REJECTION_BODY: &str = r#"{"error":"too many connections"}"#;
/// What a client shows for that reply instead of the raw body.
pub(crate) const DAEMON_BUSY_MESSAGE: &str = "daemon busy: too many connections";

/// A reply body as a JSON value, for the code that still assembles documents of several types
/// (the control plane's published snapshot).
#[allow(clippy::expect_used)] // INVARIANT: a derived `Serialize` over plain data cannot fail
pub(crate) fn to_value<T: serde::Serialize>(body: &T) -> serde_json::Value {
    serde_json::to_value(body).expect("a reply body serializes")
}

/// A reply body as JSON text.
#[allow(clippy::expect_used)] // INVARIANT: a derived `Serialize` over plain data cannot fail
pub(crate) fn to_json<T: serde::Serialize>(body: &T) -> String {
    serde_json::to_string(body).expect("a reply body serializes")
}
