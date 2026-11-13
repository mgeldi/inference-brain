//! `POST /gateway/token`: the public port takes up the bearer token the keyring holds now (WIN-217).
//!
//! The window's "Generate new" stores a fresh token in the OS keyring (`desktop::token`), and the
//! daemon read the keyring only at its start: until a restart the key the window showed and copied
//! was refused with 401 and the old one still served. This route is the door that closes that gap:
//! the daemon reads the keyring again, with no lock held, and swaps the value into the port's
//! [`Auth`](crate::inference_gateway::Auth) — from the next request head on the new value is the
//! only one accepted, and the old one is refused.
//!
//! The rules of the token's life hold here as at a start (R-M3-48): a keyring that answers nothing
//! leaves the token the port holds in place (a refused read never rotates or drops a value), and
//! the value is never in the reply, an event or a log line. A port in `off` mode has no token to
//! take up and says so. Answered without the lifecycle worker: it starts, stops and reloads
//! nothing.

use crate::control_error::error_json;
use crate::credentials;
use crate::inference_gateway::{Auth, GatewayToken, TOKEN_CREDENTIAL};
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use std::sync::{Arc, Mutex};

type Response = (u16, String);

/// Reads the keyring and hands the value to the port. The supervisor's lock is held only to take
/// the port's head policy out; the keyring is read after it is let go (rule 2).
pub(super) fn reload(supervisor: &Mutex<Supervisor>) -> Response {
    let auth = supervisor
        .lock_recover()
        .sleep
        .gateway()
        .map(crate::inference_gateway::GatewayPorts::auth);
    let Some(auth) = auth else {
        return error_json(503, "the public inference port is not bound");
    };
    take_up(&auth, credentials::read(TOKEN_CREDENTIAL))
}

/// What the port does with the keyring's answer: a value replaces the token, a refused read
/// replaces nothing. The words of a refusal name the keyring, never a value.
fn take_up(auth: &Arc<Auth>, read: Result<String, credentials::CredentialError>) -> Response {
    match read {
        Ok(value) => {
            if auth.replace_token(GatewayToken::new(value)) {
                (200, "{\"ok\":true,\"auth\":\"token\"}".to_owned())
            } else {
                error_json(
                    409,
                    "the public inference port asks for no token ([settings].gateway_auth = \"off\")",
                )
            }
        }
        Err(read) => error_json(
            503,
            &format!(
                "the keyring could not be read ({read}); the port keeps the token it holds until it can"
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "synthetic-old-token-value";
    const NEW: &str = "synthetic-new-token-value";

    /// WIN-217: the key the window stored is the port's from the next request on, and the old
    /// one is refused from that moment. The reply carries no value.
    #[test]
    fn a_new_key_is_taken_up_at_once_and_the_old_one_is_refused() {
        let auth = Auth::token(GatewayToken::new(OLD.into()), Vec::new());
        let (status, body) = take_up(&auth, Ok(NEW.to_owned()));
        assert_eq!(status, 200, "{body}");
        assert!(!body.contains(NEW) && !body.contains(OLD), "{body}");
        assert!(auth.accepts(&format!("Bearer {NEW}")), "the new key serves");
        assert!(
            !auth.accepts(&format!("Bearer {OLD}")),
            "the old key is refused"
        );
    }

    /// A keyring that could not be read leaves the token the port holds (R-M3-48): nothing is
    /// dropped or rotated on a refusal, and the refusal names no value.
    #[test]
    fn a_refused_read_keeps_the_token_the_port_holds() {
        let auth = Auth::token(GatewayToken::new(OLD.into()), Vec::new());
        let refused = credentials::CredentialError::Unreadable {
            name: TOKEN_CREDENTIAL.to_owned(),
            detail: "Access is denied. (os error 5)".to_owned(),
        };
        let (status, body) = take_up(&auth, Err(refused));
        assert_eq!(status, 503, "{body}");
        assert!(!body.contains(OLD), "{body}");
        assert!(
            auth.accepts(&format!("Bearer {OLD}")),
            "the old key still serves"
        );
    }

    /// A port in `off` mode has no token to take up, and keeps none.
    #[test]
    fn an_open_port_takes_up_no_token() {
        let auth = Auth::open_allowing(Vec::new());
        let (status, body) = take_up(&auth, Ok(NEW.to_owned()));
        assert_eq!(status, 409, "{body}");
        assert!(!auth.accepts(&format!("Bearer {NEW}")));
    }
}
