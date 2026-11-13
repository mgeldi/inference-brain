//! The token door: three ways for a window to touch the gateway's bearer token, and no fourth.
//!
//! The value lives in the OS keyring under [`crate::inference_gateway::TOKEN_CREDENTIAL`] and is
//! read by Rust, on the thread of the command that asked. It goes out three ways and no other:
//! [`copy`] hands it to a [`SecretSink`] (the clipboard, which the webview cannot read back),
//! [`reveal`] returns a [`RevealedToken`] a component shows for thirty seconds, and [`regenerate`]
//! draws 32 OS-random bytes, stores them, and answers with nothing but the fact. The value is
//! never in an event, an error, a `Debug`, a `Display`, a preference file, a store, a route, a log
//! line or a return of `regenerate` — the tests of Task 2 plant a canary and look.
//!
//! The rules the daemon's own token life keeps (R-M3-48) are the rules here: the keyring is the
//! source, a read that fails is reported and never answers with a fresh value, and a new value is
//! stored before anything is said about it. The daemon reads the keyring at its start, and takes a
//! new value up at once when the core asks it to (`POST /gateway/token`, WIN-217); a daemon that
//! cannot needs a restart, the word of [`Notice::TokenRegenerated`].
//!
//! [`RevealedToken`] is the crate's discipline for a value it must not leave: redacted in `Debug`
//! and `Display`, no `Serialize` at all, and its bytes filled with zeros when it drops — the same
//! pattern `credentials::Secret` keeps, on a `Vec<u8>` so the fill needs no `unsafe`. Every copy
//! the module makes on the way is a move of the same allocation (the keyring's `String` becomes
//! the token's bytes, the hex digits are written into one buffer) or is filled with zeros before
//! it is freed (the random bytes), so no temporary outlives the token.

use super::error::DesktopError;
use crate::credentials;
use crate::inference_gateway::TOKEN_CREDENTIAL;
use crate::platform::machine::random_bytes;

/// The bytes a fresh token is drawn from, as the daemon draws its own.
const TOKEN_BYTES: usize = 32;
/// The lowercase hex digits the gateway compares.
const HEX: [u8; 16] = *b"0123456789abcdef";

/// The door a shell opens for the clipboard: Rust writes the value there, the webview never holds
/// it, and the sink's own failure is the shell's to show.
pub trait SecretSink: Send + Sync {
    /// Writes the secret to where the caller's window can paste it.
    fn write(&self, secret: &str) -> Result<(), DesktopError>;
}

/// A gateway token, handed to one component for as long as it shows it.
///
/// `expose` is the only way its value leaves the type, and the value is zeroed when the token
/// drops. It has no `Clone` and no `Serialize`: a revealed token cannot be put in a store, an
/// event, a route or a log by construction.
pub struct RevealedToken {
    value: Vec<u8>,
}

impl RevealedToken {
    /// The value, for the one caller that may show it.
    pub fn expose(&self) -> &str {
        std::str::from_utf8(&self.value).unwrap_or_default()
    }

    /// A token read from the keyring: the `String` the credential layer returned is moved in, not
    /// copied.
    fn read() -> Result<Self, DesktopError> {
        let value = credentials::read_for_operator(TOKEN_CREDENTIAL).map_err(|source| {
            DesktopError::Token {
                source: DesktopError::cause(source),
            }
        })?;
        Ok(Self {
            value: value.into_bytes(),
        })
    }

    /// A fresh token, drawn from the operating system's own source, in the lowercase hex the
    /// gateway compares. The random bytes are zeroed once the digits are written.
    fn fresh() -> Result<Self, DesktopError> {
        let mut bytes = random_bytes(TOKEN_BYTES).map_err(|source| DesktopError::Token {
            source: DesktopError::cause(source),
        })?;
        let mut digits = Vec::with_capacity(TOKEN_BYTES * 2);
        for byte in &bytes {
            digits.push(HEX[usize::from(byte >> 4)]);
            digits.push(HEX[usize::from(byte & 0x0f)]);
        }
        bytes.fill(0);
        std::hint::black_box(&bytes);
        Ok(Self { value: digits })
    }
}

impl std::fmt::Debug for RevealedToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("RevealedToken([redacted])")
    }
}

impl std::fmt::Display for RevealedToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("[redacted]")
    }
}

impl Drop for RevealedToken {
    fn drop(&mut self) {
        self.value.fill(0);
        std::hint::black_box(&self.value);
    }
}

/// [`RevealedToken`], as the keyring holds it: the same bytes, through the daemon's own type, for
/// the store of a new one.
fn stored(token: &RevealedToken) -> Result<(), DesktopError> {
    credentials::store(TOKEN_CREDENTIAL, token.expose()).map_err(|source| DesktopError::Token {
        source: DesktopError::cause(source),
    })
}

/// The shape a token of this build has: 32 bytes of entropy written as lowercase hex, as the
/// daemon writes its own. The test of the door — Unix, like the door's tests, because it reads a
/// keyring fake — checks what the door stored against this.
#[cfg(all(test, unix))]
pub(crate) fn shaped(value: &str) -> bool {
    value.len() == TOKEN_BYTES * 2
        && value.chars().all(|nibble| nibble.is_ascii_hexdigit())
        && value.chars().all(|nibble| !nibble.is_ascii_uppercase())
}

/// The first door: the value, into the sink. A window that copies never sees what it copied.
pub(crate) fn copy(sink: &dyn SecretSink) -> Result<(), DesktopError> {
    let token = RevealedToken::read()?;
    sink.write(token.expose())
}

/// The second door: the value, for the component that shows it.
pub(crate) fn reveal() -> Result<RevealedToken, DesktopError> {
    RevealedToken::read()
}

/// The third door: a fresh value, stored. Nothing of it comes back; the caller is told to restart
/// the daemon, which is where the word of the notice comes from.
pub(crate) fn regenerate() -> Result<(), DesktopError> {
    let token = RevealedToken::fresh()?;
    stored(&token)?;
    Ok(())
}
