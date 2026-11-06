//! The mutations the cockpit sends to the daemon: switch, mode, context probe (start, estimate,
//! apply, cancel), fallback, stop, restart and taking the GPU back from a lease holder.
//!
//! `ActionWorker` runs at most one `PendingAction` at a time on a thread of its own (`start`
//! refuses a second one) and the UI polls it (`poll`), so neither input handling nor rendering
//! waits on the daemon. `execute_action` maps an action to its control-API request. `summarize`
//! turns a finished `ActionOutcome` into the footer toast: `✓ <label>` on success (the daemon's
//! reply is not shown) and `✕ <label>: <reason>` on failure, the reason being the `error` or
//! `message` field of the daemon's JSON reply, else `HTTP <status>`, else the first line of the
//! error, cut to `REASON_CHARS`.

use super::client::tui_switch_anyway_request;
use super::cockpit::state::{TOAST_LIFETIME, Toast, ToastKind};
use super::{
    Instant, Path, PathBuf, PendingAction, TuiError, tui_context_probe_estimate_request,
    tui_context_probe_start_request, tui_mode_request, tui_switch_request,
};
use crate::protocol::client::{ControlClient, MUTATION_TIMEOUT};
use crate::protocol::energy::{AppliesWord, TariffAppliedDto, TariffRequest};
use crate::protocol::error::ClientError;
use serde_json::Value;
use std::sync::mpsc::{self, Receiver};
use std::thread;

/// The longest failure reason a toast carries.
pub(crate) const REASON_CHARS: usize = 80;

/// What a finished action came to: the action, and the daemon's answer or the error.
#[derive(Debug)]
pub(crate) struct ActionOutcome {
    pub action: PendingAction,
    pub result: Result<String, TuiError>,
}

impl ActionOutcome {
    /// What the footer calls the action.
    pub(crate) fn label(&self) -> String {
        self.action.label()
    }
}

/// At most one mutation can be running. The UI only starts work and polls its
/// completion; neither input handling nor rendering waits on the daemon.
pub(super) struct ActionWorker {
    socket: PathBuf,
    /// The action in flight, with the channel its answer arrives on.
    running: Option<(PendingAction, Receiver<Result<String, TuiError>>)>,
    /// The last finished action, until the cockpit has taken it.
    outcome: Option<ActionOutcome>,
}

impl ActionWorker {
    pub(super) fn new(socket: PathBuf) -> Self {
        Self {
            socket,
            running: None,
            outcome: None,
        }
    }

    pub(super) fn is_idle(&self) -> bool {
        self.running.is_none()
    }

    /// Hands `action` to a thread; `false` when another one is still running.
    pub(super) fn start(&mut self, action: PendingAction) -> bool {
        if !self.is_idle() {
            return false;
        }
        let socket = self.socket.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let sent = action.clone();
        self.running = Some((action, rx));
        thread::spawn(move || {
            // best effort: the cockpit closed before the action finished
            let _ = tx.send(execute_action(&socket, &sent));
        });
        true
    }

    /// True only when a completion was consumed, so the caller can wake refresh.
    pub(super) fn poll(&mut self) -> bool {
        let Some((action, rx)) = &self.running else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err(TuiError::ActionWorkerDisconnected),
        };
        self.outcome = Some(ActionOutcome {
            action: action.clone(),
            result,
        });
        self.running = None;
        true
    }

    /// The outcome of the action the last [`poll`](Self::poll) consumed, once.
    pub(super) fn take_outcome(&mut self) -> Option<ActionOutcome> {
        self.outcome.take()
    }
}

/// The one-line footer message for a finished action, never a raw body: a success is
/// `✓ <label>` and clears after [`TOAST_LIFETIME`], a failure `✕ <label>: <reason>` and stays
/// until dismissed. The price changes say their own words, and so does the hand-over of the
/// settings price: the daemon's answer decides whether it was moved or left where it is.
pub(crate) fn summarize(outcome: &ActionOutcome, now: Instant) -> Option<Toast> {
    let success = match &outcome.action {
        // The words the footer uses today; `label` is only the running action's.
        PendingAction::SetTariff { .. } => return set_tariff_toast(outcome, now),
        PendingAction::MigrateTariff { .. } => return migrate_tariff_toast(outcome, now),
        PendingAction::ClearTariff => "electricity price cleared",
        action => return generic_toast(action, outcome, now),
    };
    match &outcome.result {
        Ok(_) => Some(Toast {
            text: format!("✓ {success}"),
            kind: ToastKind::Success,
            expires: Some(now + TOAST_LIFETIME),
        }),
        Err(error) => Some(Toast {
            text: format!("✕ electricity price not saved: {}", failure_reason(error)),
            kind: ToastKind::Error,
            expires: None,
        }),
    }
}

/// The price a change comes to: `✓ <the label>` on success, the daemon's words after
/// `✕ electricity price not saved:` on failure.
fn set_tariff_toast(outcome: &ActionOutcome, now: Instant) -> Option<Toast> {
    let text = match &outcome.result {
        Ok(_) => format!("✓ {}", outcome.label()),
        Err(error) => format!("✕ electricity price not saved: {}", failure_reason(error)),
    };
    Some(Toast {
        text,
        kind: match outcome.result.is_ok() {
            true => ToastKind::Success,
            false => ToastKind::Error,
        },
        expires: outcome.result.is_ok().then(|| now + TOAST_LIFETIME),
    })
}

/// The hand-over of the settings price in the daemon's own words: a `200` that applied the
/// price is `✓ electricity price moved to the background service`; a `200` that left the
/// tariff alone is a service that already had a price, and the older one was dropped, not
/// moved. A failed send says so like any failed save, and the key stays for the next run.
fn migrate_tariff_toast(outcome: &ActionOutcome, now: Instant) -> Option<Toast> {
    let PendingAction::MigrateTariff { per_kwh } = &outcome.action else {
        return None;
    };
    match &outcome.result {
        Ok(body) if handover_applied(body) => Some(Toast {
            text: "✓ electricity price moved to the background service".to_string(),
            kind: ToastKind::Success,
            expires: Some(now + TOAST_LIFETIME),
        }),
        Ok(_) => Some(Toast {
            text: super::cockpit::energy_handover::dropped_words(*per_kwh),
            kind: ToastKind::Info,
            expires: Some(now + TOAST_LIFETIME),
        }),
        Err(error) => Some(Toast {
            text: format!("✕ {}: {}", outcome.label(), failure_reason(error)),
            kind: ToastKind::Error,
            expires: None,
        }),
    }
}

/// Whether the daemon's reply to the hand-over took the price: a `200` we cannot read as the
/// daemon's own shape was handled by the daemon and counts as applied; only a well-formed
/// `applied: false` is the service that already had a price.
fn handover_applied(body: &str) -> bool {
    serde_json::from_str::<TariffAppliedDto>(body)
        .map(|reply| reply.applied)
        .unwrap_or(true)
}

/// The words of an ordinary action: `✓ <label>` or `✕ <label>: <reason>`.
fn generic_toast(action: &PendingAction, outcome: &ActionOutcome, now: Instant) -> Option<Toast> {
    match &outcome.result {
        Ok(_) => Some(Toast {
            text: format!("✓ {}", action.label()),
            kind: ToastKind::Success,
            expires: Some(now + TOAST_LIFETIME),
        }),
        Err(error) => Some(Toast {
            text: format!("✕ {}: {}", action.label(), failure_reason(error)),
            kind: ToastKind::Error,
            expires: None,
        }),
    }
}

/// Why an action failed, in one line: the `error` field of the daemon's JSON body, else the
/// first line of what the client reported, cut at a word.
fn failure_reason(error: &TuiError) -> String {
    let text = error.to_string();
    // The client reports a refusal as `HTTP <status>: <body>`, except the busy daemon's, which
    // has a message of its own.
    let (status, body) = match error {
        TuiError::Request(client @ ClientError::Status(reply)) if !client.is_daemon_busy() => {
            (Some(reply.code), reply.body.as_str())
        }
        _ => (None, text.as_str()),
    };
    if let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(body.trim()) {
        // A JSON body is never shown as it is: its message, or at least the status.
        let message = ["error", "message"].iter().find_map(|key| {
            fields
                .get(*key)?
                .as_str()
                .filter(|text| !text.trim().is_empty())
        });
        return match (message, status) {
            (Some(message), _) => first_line(message, REASON_CHARS),
            (None, Some(status)) => format!("HTTP {status}"),
            (None, None) => "the daemon refused".to_string(),
        };
    }
    first_line(&text, REASON_CHARS)
}

/// The first line of `text`, cut at a word boundary to at most `limit` characters, with `…`
/// where something was left out. A first word longer than the limit is cut where it stands.
pub(crate) fn first_line(text: &str, limit: usize) -> String {
    let mut lines = text.trim().lines();
    let line = lines.next().unwrap_or_default().trim();
    let more = lines.next().is_some();
    if line.chars().count() <= limit {
        return if more {
            format!("{line}…")
        } else {
            line.to_string()
        };
    }
    let head: String = line.chars().take(limit).collect();
    // The last word is whole only when a space follows it; a word that would not fit the
    // limit even on a line of its own has no boundary to cut at and is cut where it stands.
    let kept = match head.rfind(' ') {
        _ if line.chars().nth(limit) == Some(' ') => head.as_str(),
        Some(at) => {
            let word_start = head[..=at].chars().count();
            let word = line.chars().skip(word_start).take_while(|ch| *ch != ' ');
            if word.count() > limit {
                head.as_str()
            } else {
                &head[..at]
            }
        }
        None => head.as_str(),
    };
    format!("{}…", kept.trim_end())
}

pub(super) fn execute_action(socket: &Path, action: &PendingAction) -> Result<String, TuiError> {
    let client = ControlClient::new(socket);
    let reply = match action {
        // The price rows: the tariff the daemon prices energy with, in the currency the
        // tariff already is, else the euro; a change applies from this moment.
        PendingAction::SetTariff { per_kwh, currency } => client.post_text(
            "/energy/tariff",
            &set_tariff_request(*per_kwh, currency),
            MUTATION_TIMEOUT,
        ),
        PendingAction::ClearTariff => {
            client.post_text("/energy/tariff", &clear_tariff_request(), MUTATION_TIMEOUT)
        }
        PendingAction::MigrateTariff { per_kwh } => client.post_text(
            "/energy/tariff",
            &migrate_tariff_request(*per_kwh),
            MUTATION_TIMEOUT,
        ),
        PendingAction::Switch { model } => {
            client.post_text("/switch", &tui_switch_request(model), MUTATION_TIMEOUT)
        }
        PendingAction::SwitchAnyway { model } => client.post_text(
            "/switch",
            &tui_switch_anyway_request(model),
            MUTATION_TIMEOUT,
        ),
        PendingAction::Mode {
            mode,
            preserve_thinking,
        } => client.post_text(
            "/mode",
            &tui_mode_request(mode, *preserve_thinking),
            MUTATION_TIMEOUT,
        ),
        PendingAction::ContextProbeStart { model, profile } => client.post_text(
            "/context-probe/start",
            &tui_context_probe_start_request(model, *profile),
            MUTATION_TIMEOUT,
        ),
        PendingAction::ContextProbeEstimate { model } => client.post_text(
            "/context-probe/estimate",
            &tui_context_probe_estimate_request(model),
            MUTATION_TIMEOUT,
        ),
        PendingAction::ContextProbeApply => {
            client.post_empty_text("/context-probe/apply", MUTATION_TIMEOUT)
        }
        PendingAction::ContextProbeCancel => {
            client.post_empty_text("/context-probe/cancel", MUTATION_TIMEOUT)
        }
        PendingAction::Fallback => client.post_empty_text("/fallback", MUTATION_TIMEOUT),
        PendingAction::Stop => client.post_empty_text("/stop", MUTATION_TIMEOUT),
        PendingAction::Restart => client.post_empty_text("/restart", MUTATION_TIMEOUT),
        PendingAction::LeaseRevoke => client.post_empty_text("/lease/revoke", MUTATION_TIMEOUT),
    };
    Ok(reply?)
}

/// The tariff a set asks for: the price in the currency the tariff already is, from now on.
fn set_tariff_request(per_kwh: f64, currency: &str) -> TariffRequest {
    TariffRequest {
        per_kwh: Some(per_kwh),
        currency: Some(currency.to_string()),
        applies: AppliesWord::FromNow,
        ..TariffRequest::default()
    }
}

/// The tariff a clear asks for.
fn clear_tariff_request() -> TariffRequest {
    TariffRequest {
        clear: true,
        ..TariffRequest::default()
    }
}

/// The one-time hand-over of the settings price: euros, for the whole history, only when the
/// daemon holds no price yet; a `200` that left it unchanged is the other client's price.
fn migrate_tariff_request(per_kwh: f64) -> TariffRequest {
    TariffRequest {
        per_kwh: Some(per_kwh),
        currency: Some("EUR".to_string()),
        applies: AppliesWord::WholeHistory,
        if_absent: true,
        ..TariffRequest::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::error::refusal;

    #[test]
    fn a_long_action_label_does_not_hide_the_failure_reason() {
        let mut worker = ActionWorker::new(PathBuf::new());
        let (tx, rx) = mpsc::sync_channel(1);
        worker.running = Some((
            PendingAction::Switch {
                model: "long-profile-".repeat(20),
            },
            rx,
        ));
        tx.send(Err(refusal(409, "transition already running")))
            .unwrap();
        assert!(worker.poll());
        assert!(worker.is_idle());
        let toast = summarize(&worker.take_outcome().expect("an outcome"), Instant::now())
            .expect("a failed action always leaves a footer message");
        // The footer message names what failed first, then the label, which may be long.
        assert!(
            toast.text.starts_with("✕ switch to long-profile-"),
            "{}",
            toast.text
        );
        assert!(
            toast.text.ends_with(": transition already running"),
            "{}",
            toast.text
        );
        assert_eq!(toast.kind, ToastKind::Error);
    }
}

/// What the cockpit makes of a finished action: the request it sends and the footer message
/// its outcome becomes.
#[cfg(test)]
mod cockpit_action_tests {
    use super::*;
    #[cfg(unix)]
    use crate::testkit::TempDir;
    use crate::tui::error::{failure_with_text, refusal};
    use std::time::Duration;

    fn failed(action: PendingAction, error: TuiError) -> Toast {
        let outcome = ActionOutcome {
            action,
            result: Err(error),
        };
        summarize(&outcome, Instant::now()).expect("a failed action always leaves a footer message")
    }

    #[cfg(unix)]
    #[test]
    fn lease_revoke_posts_to_lease_revoke() {
        use crate::platform::ipc::UnixListener;
        use std::io::{Read, Write};
        // a short path: a Unix socket address holds about 100 bytes
        let temp = TempDir::new("revoke");
        let socket = temp.join("s");
        let listener = UnixListener::bind(&socket).unwrap();
        let daemon = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0u8; 256];
            while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                let read = stream.read(&mut chunk).unwrap();
                request.extend_from_slice(&chunk[..read]);
            }
            let body = "{\"ok\":true}";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            let head = String::from_utf8_lossy(&request).to_string();
            let request_line = head.lines().next().unwrap().to_string();
            (request_line, head.contains("Content-Length: 0\r\n"))
        });
        let mut worker = ActionWorker::new(socket);
        assert!(worker.start(PendingAction::LeaseRevoke));
        while !worker.poll() {
            thread::sleep(std::time::Duration::from_millis(5));
        }
        let (request_line, empty_body) = daemon.join().unwrap();
        assert!(request_line.starts_with("POST /lease/revoke "));
        assert!(empty_body, "the request carries no body");
        // The cockpit takes the outcome once.
        let outcome = worker.take_outcome().expect("an outcome");
        assert_eq!(outcome.label(), "take the GPU back");
        assert_eq!(outcome.result.unwrap(), "{\"ok\":true}");
        assert!(worker.take_outcome().is_none());
    }

    #[test]
    fn toast_summarizes_json_error_body() {
        let toast = failed(
            PendingAction::Restart,
            refusal(
                409,
                "{\"ok\":false,\"error\":\"transition already running\"}",
            ),
        );
        assert_eq!(toast.text, "✕ restart: transition already running");
        assert_eq!(toast.kind, ToastKind::Error);
        assert_eq!(toast.expires, None, "an error stays until Esc");
        // A JSON body without an error field says its message, or at least the status; never
        // the body itself.
        assert_eq!(
            failed(
                PendingAction::Stop,
                refusal(500, "{\"message\":\"no fallback\"}")
            )
            .text,
            "✕ stop to fallback: no fallback"
        );
        assert_eq!(
            failed(
                PendingAction::Restart,
                refusal(503, "{\"ok\":false,\"phase\":\"saving_cache\"}")
            )
            .text,
            "✕ restart: HTTP 503"
        );
        // A body that is not JSON keeps the client's words, as the first line only.
        assert_eq!(
            failed(
                PendingAction::Restart,
                refusal(409, "transition already running\nsecond line")
            )
            .text,
            "✕ restart: HTTP 409: transition already running…"
        );
        assert_eq!(
            failed(
                PendingAction::Restart,
                failure_with_text("connect /run/inference.sock: No such file")
            )
            .text,
            "✕ restart: connect /run/inference.sock: No such file"
        );
    }

    #[test]
    fn a_long_reason_is_cut_at_a_word_and_a_single_long_word_where_it_stands() {
        let text = failed(PendingAction::Restart, refusal(409, &"reason ".repeat(30))).text;
        let reason = text.strip_prefix("✕ restart: ").expect("the label");
        assert!(reason.ends_with("reason…"), "{reason}");
        assert!(reason.chars().count() <= 81, "{reason}");

        // One word with no space in it has no boundary to cut at.
        let text = failed(PendingAction::Restart, refusal(502, &"x".repeat(200))).text;
        let reason = text.strip_prefix("✕ restart: ").expect("the label");
        assert_eq!(reason.chars().count(), 81, "{reason}");
        assert!(reason.starts_with("HTTP 502: xxx") && reason.ends_with('…'));
        let json = failed(
            PendingAction::Restart,
            refusal(502, &format!("{{\"error\":\"{}\"}}", "y".repeat(200))),
        )
        .text;
        assert_eq!(json.chars().count(), "✕ restart: ".chars().count() + 81);
    }

    #[test]
    fn a_label_with_a_colon_is_not_taken_apart() {
        let outcome = |result: Result<String, TuiError>| ActionOutcome {
            action: PendingAction::Switch {
                model: "team: draft-27b".to_string(),
            },
            result,
        };
        let now = Instant::now();
        assert_eq!(
            summarize(&outcome(Ok("{\"ok\":true}".to_string())), now)
                .expect("a finished action always leaves a footer message")
                .text,
            "✓ switch to team: draft-27b"
        );
        assert_eq!(
            summarize(&outcome(Err(refusal(409, "{\"error\":\"busy\"}"))), now)
                .expect("a failed action always leaves a footer message")
                .text,
            "✕ switch to team: draft-27b: busy"
        );
    }

    #[test]
    fn success_toast_expires_after_8s() {
        let now = Instant::now();
        let toast = summarize(
            &ActionOutcome {
                action: PendingAction::Restart,
                result: Ok("{\"ok\":true,\"pid\":4242}".to_string()),
            },
            now,
        )
        .expect("a finished action always leaves a footer message");
        assert_eq!(toast.text, "✓ restart", "the body is never shown");
        assert_eq!(toast.kind, ToastKind::Success);
        assert_eq!(toast.expires, Some(now + Duration::from_secs(8)));
    }

    #[test]
    fn the_tariff_actions_say_their_own_words() {
        let now = Instant::now();
        let outcome = |action: PendingAction, result: Result<String, TuiError>| ActionOutcome {
            action,
            result,
        };
        let set = PendingAction::SetTariff {
            per_kwh: 0.32,
            currency: "EUR".to_string(),
        };
        let ok = || Ok("{}".to_string());
        let busy = || Err(refusal(409, "{\"error\":\"busy\"}"));
        assert_eq!(
            summarize(&outcome(set.clone(), ok()), now)
                .expect("a finished action always leaves a footer message")
                .text,
            "✓ electricity price 0.32 €/kWh"
        );
        assert_eq!(
            summarize(&outcome(set, busy()), now)
                .expect("a failed action always leaves a footer message")
                .text,
            "✕ electricity price not saved: busy"
        );
        assert_eq!(
            summarize(&outcome(PendingAction::ClearTariff, ok()), now)
                .expect("a finished action always leaves a footer message")
                .text,
            "✓ electricity price cleared"
        );
        assert_eq!(
            summarize(&outcome(PendingAction::ClearTariff, busy()), now)
                .expect("a failed action always leaves a footer message")
                .text,
            "✕ electricity price not saved: busy"
        );
        assert_eq!(
            summarize(
                &outcome(PendingAction::MigrateTariff { per_kwh: 0.32 }, ok()),
                now
            )
            .expect("a finished action always leaves a footer message")
            .text,
            "✓ electricity price moved to the background service"
        );
        // A failed move replaces the running message with the error: the price stays where it is,
        // and the next run tries again.
        assert_eq!(
            summarize(
                &outcome(
                    PendingAction::MigrateTariff { per_kwh: 0.32 },
                    Err(refusal(409, "{\"error\":\"busy\"}")),
                ),
                now
            )
            .expect("a failed move leaves the footer saying so")
            .text,
            "✕ move the electricity price to the background service: busy"
        );
    }
}
