//! The shell's half of the timing probes (`inference_brain::desktop::timing`): what it says to
//! `desktop.log` and the two readings only it can take, an event's size and a page's paint.
//!
//! The library keeps the figures and does not log; this module says them, and only while
//! `INFERENCE_BRAIN_TIMING=1` made the probes active. The table is said when the window is
//! destroyed and when the process leaves ([`say_table`]), the start-up timeline once, when the first
//! page reports ([`page_painted`]). Every function is a no-op that takes no lock while the probes
//! are off. The words of a line are `key=value`, written by the library (`Timing::lines`).

use std::time::Duration;

use inference_brain::desktop::Listing;
use inference_brain::desktop::timing::{self, Kind, Stopwatch};

/// Says the table, one line per name, as `at` names the moment (`window_closed`, `exit`).
pub(crate) fn say_table(at: &str) {
    if let Some(timing) = timing::active() {
        for line in timing.lines(at) {
            say!("inference-brain: {line}");
        }
    }
}

/// An event has gone out: files the time its payload took to make and the time of the payload and
/// the send together under the channel, and the payload's size beside them. `made` and `sending`
/// are the two readings the caller took; `bytes` is the length of the payload as JSON, worked out
/// only when the probes are on.
pub(crate) fn event_sent(
    channel: &'static str,
    made: Option<Duration>,
    sending: &Stopwatch,
    bytes: Option<usize>,
) {
    let (Some(timing), Some(made)) = (timing::active(), made) else {
        return;
    };
    let sent = sending.elapsed().unwrap_or_default();
    timing.record(Kind::Payload, channel, made);
    timing.record(Kind::Event, channel, made.saturating_add(sent));
    if let Some(bytes) = bytes {
        timing.record_bytes(Kind::Event, channel, bytes);
    }
}

/// The dashboard event that went out without its model list: counted under this name, with its
/// own size, so the table says how many documents carried the list and how many did not.
const DASHBOARD_NO_LIST: &str = "ib://dashboard-no-list";

/// The name an event of `channel` is filed under: a dashboard written without its list has its own.
pub(crate) fn event_name(channel: &'static str, listing: Listing) -> &'static str {
    if channel == "ib://dashboard" && listing == Listing::Held {
        DASHBOARD_NO_LIST
    } else {
        channel
    }
}

/// The dashboard event that was not sent because the window holds that document: counted under
/// this name in the table, with no time, so the table says how many polls the rule held back.
const DASHBOARD_HELD_BACK: &str = "ib://dashboard-held-back";

/// An event was held back (`Sent`): files one sample under [`DASHBOARD_HELD_BACK`].
pub(crate) fn event_held_back(channel: &str) {
    if channel != "ib://dashboard" {
        return;
    }
    if let Some(timing) = timing::active() {
        timing.record(Kind::Event, DASHBOARD_HELD_BACK, Duration::ZERO);
    }
}

/// The length of a payload as the toolkit will write it, for the probes; 0 for one that cannot be
/// written (the event is then not sent either).
pub(crate) fn json_bytes(payload: &serde_json::Value) -> Option<usize> {
    timing::active()?;
    Some(serde_json::to_vec(payload).map_or(0, |bytes| bytes.len()))
}

/// A page has reported that it painted, `painted` after the window was built: files the paint, and
/// the first time says the start-up timeline, with the core's own steps.
pub(crate) fn page_painted(painted: Option<Duration>) {
    let Some(timing) = timing::active() else {
        return;
    };
    if let Some(painted) = painted {
        timing.record(Kind::Window, "page_paint", painted);
    }
    timing.mark("ready");
    if let Some(line) = timing.startup_line(painted) {
        say!("inference-brain: {line}");
    }
}
