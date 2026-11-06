//! The gateway's bearer token: read from the OS keyring at the daemon's start, generated and
//! stored on a genuine first start, and never rotated by a read error (T-043, R-1, R-M3-48).
//!
//! The one secret the product generates for itself. `prepare` is the daemon's whole life of it,
//! and it answers three facts of the keyring, in order:
//!
//! * **The keyring has the token.** It is read and used. The restart keeps the value its clients
//!   were given, which is the point of storing it.
//! * **The keyring answered "no such item"** — on Linux `secret-tool lookup` with a bare exit 1
//!   and nothing on either stream, on Windows Credential Manager with `CredReadW` failing with
//!   `ERROR_NOT_FOUND`. Both stores answer that as one variant,
//!   `credentials::CredentialError::Missing`, and nothing else answers it (N-1). That is a
//!   first start: one token is generated, stored, and used. **A store that fails after that miss
//!   leaves the port unusable**: the generated value is dropped, not kept in memory.
//! * **The keyring could not be asked** — locked, unreachable, empty of an answer, a tool that
//!   failed with a code, a text on stderr, or a signal (`Unreadable`, `TimedOut`, `Read`, `Io`,
//!   `Rejected`, `Empty`, and every other error). On Windows the same `Unreadable` is the answer
//!   of every `CredReadW` failure that is not `ERROR_NOT_FOUND` — access denied, no logon session
//!   for a service account — and of a credential that carries no value or no text (N-1: the
//!   version that read all of those as "there is none" rotated the token on a refused read).
//!   Nothing is generated and nothing is kept: the port is built with no token.
//!
//! The last two cases are the same answer, and it is a bound port that serves nobody: the token
//! mode stays the mode (`GET /gateway` says `auth: token`), the publish rule is the token mode's,
//! and **every request of the public port is answered 503 `gateway_token_unavailable`** — the
//! fixed words naming the keyring and the remedy, no `Retry-After` and no token text. One `Error`
//! event says the same at the start. That is deliberate (R-M3-48, and the review's Scenario A and
//! B): an unreadable token is not a secret, it is a door nobody can open, and a daemon that drew
//! a fresh token on a read error overwrites the value its clients were configured with, or runs
//! with a value `ib gateway token` cannot print. The operator fixes the keyring, or sets
//! `[settings].gateway_auth = "off"` for a loopback bind, and restarts.
//!
//! The value never leaves memory and the keyring: not in an event, a log line, a plan, an
//! identity, a `Debug`, a `Display`, the `GET /gateway` read, or a refusal. `ib gateway token`
//! prints it to the operator's terminal from the keyring — the one sanctioned door, and a clear
//! sentence when the keyring holds nothing.
//!
//! The keyring read carries the budget of a start (the daemon holds no lock here); the token
//! rides the `Auth` the gateway is built with. A non-loopback bind of a tokenless port (the `off`
//! mode) is published nowhere (D-003) — the rule lives at the gateway's door,
//! `GatewayPorts::ensure_host`.

use super::error::DaemonError;
use crate::config::GatewayAuth;
use crate::credentials;
use crate::inference_gateway::Auth;
use crate::inference_gateway::GatewayToken;
pub(crate) use crate::inference_gateway::TOKEN_CREDENTIAL;
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventLog, EventRecord, EventSeverity};
use std::sync::{Arc, Mutex};

/// The daemon's own token event: one line, of the keyring kind, with the gateway's message
/// discipline — a fact of the deployment, and nothing of the value.
fn record(events: &Arc<Mutex<EventLog>>, severity: EventSeverity, message: String) {
    events.lock_recover().record(EventRecord {
        kind: EventKind::GatewayTokenKeyring,
        severity,
        message,
        model: None,
        pid: None,
        duration_ms: None,
        preflight_facts: None,
    });
}

/// The one `Error` event of a port that has no token: what the keyring answered, what the port
/// does with that (503 to every request), and the two ways out. The words name no value: the
/// remedy is a setting, not a secret.
fn unusable(events: &Arc<Mutex<EventLog>>, because: &str) {
    record(
        events,
        EventSeverity::Error,
        format!(
            "the public inference port has no bearer token: {because}. It is bound and answers \
             every request 503 gateway_token_unavailable: no token was generated and none is kept \
             in memory. `ib gateway token` reads the same keyring, and \
             `[settings].gateway_auth = \"off\"` serves the port on a loopback bind with no token; \
             restart the daemon after either"
        ),
    );
}

/// The head policy for one daemon start: the `Auth` the gateway is built with, from the two
/// catalog keys and the keyring. `allowed_hosts` is `[settings].gateway_allowed_hosts`, passed
/// through untouched (the name rule reads it host-form, case-free).
pub(crate) fn prepare(
    mode: GatewayAuth,
    allowed_hosts: Vec<String>,
    events: &Arc<Mutex<EventLog>>,
) -> Result<Arc<Auth>, DaemonError> {
    match mode {
        // No token is asked for; `Host` and `Origin` are still checked. The publish rule at
        // `ensure_host` keeps this port loopback.
        GatewayAuth::Off => Ok(Auth::open_allowing(allowed_hosts)),
        GatewayAuth::Token => {
            match credentials::read(TOKEN_CREDENTIAL) {
                Ok(stored) => Ok(Auth::token(GatewayToken::new(stored), allowed_hosts)),
                // R-M3-48: only the keyring's own "no such item" is a first start.
                Err(read) if is_first_start(&read) => first_start(allowed_hosts, events),
                // Anything else is a keyring that could not be asked: no token is generated,
                // none is kept, and the port serves nobody until the keyring works.
                Err(read) => {
                    unusable(events, &format!("the keyring could not be read ({read})"));
                    Ok(Auth::unavailable(allowed_hosts))
                }
            }
        }
    }
}

/// The first start: generate one token, store it, and use it. A store that is refused is **not**
/// an in-memory token (R-M3-48): the generated value is dropped, the port is left answering 503
/// `gateway_token_unavailable`, and one `Error` event says so — because a token nobody can read
/// out of the keyring is a token no client can be given. The entropy the token is drawn from is
/// the daemon's to fail on: a machine that answers no random bytes starts no guarded port.
fn first_start(
    allowed_hosts: Vec<String>,
    events: &Arc<Mutex<EventLog>>,
) -> Result<Arc<Auth>, DaemonError> {
    let token =
        GatewayToken::generate().map_err(|source| DaemonError::GatewayEntropy { source })?;
    match credentials::store(TOKEN_CREDENTIAL, token.expose()) {
        Ok(()) => {
            record(
                events,
                EventSeverity::Info,
                "stored a new bearer token for the public inference port in the OS keyring \
                 (gateway-token)"
                    .to_owned(),
            );
            Ok(Auth::token(token, allowed_hosts))
        }
        Err(stored) => {
            unusable(
                events,
                &format!("the keyring refused the store of a new token ({stored})"),
            );
            // The value goes out of scope here: nothing is kept in memory.
            Ok(Auth::unavailable(allowed_hosts))
        }
    }
}

/// The token text for the operator: `ib gateway token` prints this to a terminal, the one
/// sanctioned door. The keyring's patience (a locked store asks its owner) is the caller's
/// context, not a daemon's: the CLI calls it directly. A keyring that holds no token is the
/// operator's own question answered in words, by `cli::gateway`.
pub(crate) fn token_for_operator() -> Result<String, credentials::CredentialError> {
    credentials::read_for_operator(TOKEN_CREDENTIAL)
}

/// Whether the keyring answered that no token is stored yet (the first start), as opposed to a
/// keyring that could not be asked (R-M3-48). One question, answered the same way on both stores:
/// `credentials::get_within` answers `Missing` for Linux's **bare** exit 1 with nothing on either
/// stream, and `credentials::read_answer` answers the same variant for Windows' `ERROR_NOT_FOUND`
/// (N-1) — so this is the narrow question it looks like on every platform, and a locked,
/// unreachable, refusing, empty or non-textual keyring is `Unreadable` and no first start.
/// Generating over it would rotate the token the clients hold.
fn is_first_start(read: &credentials::CredentialError) -> bool {
    matches!(read, credentials::CredentialError::Missing { .. })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R-M3-48 with N-1, pinned at the daemon's door: the **only** keyring answer that starts a
    /// token is its own "no such item", the variant both stores hand out for it. A refusal —
    /// `Unreadable`, which is what a Windows `CredReadW` failure that is not `ERROR_NOT_FOUND`
    /// becomes, and what a Linux code with text on stderr, a signal, or an absent tool becomes —
    /// is a keyring that could not be asked, and drawing a fresh token over it overwrites the
    /// value every client of the port was configured with. Portable, because both stores map their
    /// answers onto the same two variants: the Windows FFI is the cross-target build's to compile.
    #[test]
    fn only_the_keyrings_own_no_such_item_is_a_first_start() {
        let key = "gateway-token";
        assert!(
            is_first_start(&credentials::CredentialError::Missing {
                name: key.to_owned()
            }),
            "the store's own \"there is none\" is the first start"
        );
        assert!(
            !is_first_start(&credentials::CredentialError::Unreadable {
                name: key.to_owned(),
                detail: "Access is denied. (os error 5)".to_owned(),
            }),
            "a store that refused is not an empty one"
        );
        #[cfg(unix)]
        {
            for refused in [
                credentials::CredentialError::Unreadable {
                    name: key.to_owned(),
                    detail: "`secret-tool lookup` exited 2: The Secret Service is not running"
                        .to_owned(),
                },
                credentials::CredentialError::TimedOut {
                    name: key.to_owned(),
                },
                credentials::CredentialError::Empty {
                    name: key.to_owned(),
                },
                credentials::CredentialError::NotUtf8 {
                    name: key.to_owned(),
                    source: String::from_utf8(vec![0xff]).unwrap_err().utf8_error(),
                },
            ] {
                assert!(
                    !is_first_start(&refused),
                    "nothing that is not the store's own miss starts a token: {refused}"
                );
            }
        }
    }
}
