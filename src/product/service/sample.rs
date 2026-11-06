//! The Test button's request: one chat message to the model through the public inference port,
//! sent with the port's bearer token when the port demands one, and the plain words of whatever
//! went wrong.
//!
//! The port answers every peer on this machine alike (R-8), so the app's own test presents the
//! token like any other client. The token is read from the OS keyring on the job's thread, held
//! in a [`GatewayKey`] for the one request and zeroed when it drops. It is written into the
//! `Authorization` header by [`backend_http::post_json_bearer`] and nowhere else: not into the
//! job, its result, its error, an event or a log line. A port that runs without a token
//! (`gateway_auth = off`, read from `GET /gateway`) gets none, so the token is never handed to a
//! model server behind an open port.
//!
//! A refusal of the gateway is read once, here: its `code` becomes a word of
//! [`GatewayCode`] and the job fails with a sentence and the code (`ProductError::job_result`),
//! so the window words it in the person's language and the raw JSON is never shown.
//!
//! Start at [`request`] for the call and at `ProductService::gateway_key` for the token.

use super::ProductService;
use crate::backend_http::{self, BACKEND_HTTP_MAX_RESPONSE_BYTES};
use crate::control_error::Cause;
use crate::credentials::CredentialError;
use crate::http_lite::{HttpError, Limits};
use crate::inference_gateway::TOKEN_CREDENTIAL;
use crate::platform::stdio::error_line;
use crate::product::ProductError;
use crate::protocol::gateway::GatewayCode;
use crate::units::Port;
use serde_json::{Value, json};
use std::time::Duration;

/// How long a sample request may take, connecting and the model's whole answer together.
const SAMPLE_TIMEOUT: Duration = Duration::from_secs(300);

/// How long the read of the port's mode may take.
const MODE_TIMEOUT: Duration = Duration::from_secs(3);

/// Where a sample request goes.
pub(super) struct SampleTarget {
    pub(super) port: u16,
    pub(super) model: String,
}

/// The bearer token of the public port, held for one request. `Debug` names the fact of a key,
/// never its value, and the value is overwritten when the key drops.
pub(super) struct GatewayKey {
    value: String,
}

impl GatewayKey {
    pub(super) fn new(value: String) -> Self {
        Self { value }
    }
}

impl std::fmt::Debug for GatewayKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("GatewayKey([redacted])")
    }
}

impl Drop for GatewayKey {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.value).into_bytes();
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }
}

impl ProductService {
    /// The key the public port wants from the test, or `None` for a port that wants none.
    ///
    /// The port's mode is the daemon's own word (`GET /gateway`): `off` asks no key, and
    /// anything else, including a daemon that does not answer the read, is the default, `token`.
    /// A keyring that has no token, or cannot be asked, ends the test in words: sending nothing
    /// would only earn a refusal that says less.
    pub(super) fn gateway_key(&self) -> Result<Option<GatewayKey>, ProductError> {
        let mode = self.control_request("GET", "/gateway", &Value::Null, MODE_TIMEOUT);
        let open = mode
            .ok()
            .and_then(|reply| reply.get("auth").and_then(Value::as_str).map(str::to_owned))
            .is_some_and(|word| word == "off");
        if open {
            return Ok(None);
        }
        match self.inner.keyring.start().read(TOKEN_CREDENTIAL) {
            Ok(value) => Ok(Some(GatewayKey::new(value))),
            Err(CredentialError::Missing { .. }) => Err(ProductError::GatewayKeyMissing),
            Err(other) => {
                // The words for the person say what to do; what the store said is for the log.
                error_line!("[inference-brain] the gateway key could not be read: {other}");
                Err(ProductError::GatewayKeyUnreadable)
            }
        }
    }
}

/// One chat completion of at most 128 tokens through the port at `target`: its text, or a note
/// when the reply has none. `key` rides as the bearer token when the port asks for one.
pub(super) fn request(
    target: &SampleTarget,
    prompt: &str,
    key: Option<&GatewayKey>,
) -> Result<String, ProductError> {
    let body = json!({"model": target.model, "messages": [{"role":"user", "content":prompt}], "stream":false, "max_tokens":128});
    let limits = Limits::new(SAMPLE_TIMEOUT, BACKEND_HTTP_MAX_RESPONSE_BYTES);
    let port = Port::from(target.port);
    let bytes = body.to_string();
    let sent = match key {
        Some(key) => backend_http::post_json_bearer(
            port,
            "/v1/chat/completions",
            bytes.as_bytes(),
            &key.value,
            &limits,
        ),
        None => backend_http::post_json(port, "/v1/chat/completions", bytes.as_bytes(), &limits),
    };
    let answer = match sent {
        Ok(response) => Ok(response.body),
        // A model server that refuses says why in the body.
        Err(HttpError::Status(reply)) => Err(reply.body.into_bytes()),
        Err(error) => return Err(ProductError::LocalRequest(Cause::new(error))),
    };
    let (Ok(bytes) | Err(bytes)) = &answer;
    let value: Value = serde_json::from_slice(bytes).map_err(ProductError::LocalResponse)?;
    if answer.is_err() {
        return Err(refusal(&value));
    }
    Ok(value
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or("The backend returned a response without chat content.")
        .to_owned())
}

/// The refusal a reply body is. The gateway's own refusals have the shape
/// `{"error":{"message","type":"inference_gateway","code"}}`; a model server behind it answers in
/// its own, which stays as it said it.
fn refusal(value: &Value) -> ProductError {
    let error = value.get("error").unwrap_or(value);
    let gateway = error.get("type").and_then(Value::as_str) == Some("inference_gateway");
    let code = error
        .get("code")
        .and_then(Value::as_str)
        .filter(|_| gateway)
        .and_then(|word| word.parse::<GatewayCode>().ok().map(|_| word.to_owned()));
    match code {
        Some(code) => ProductError::GatewayRefused {
            message: error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            code,
        },
        None => ProductError::BackendRefused(error.clone()),
    }
}

/// The sentence for a code the person can act on; the other codes keep the gateway's own
/// sentence. English here, in the words of `docs/development/copy.md`; the window words the same
/// codes in its own languages, and its English values are these sentences.
pub(crate) fn gateway_words(code: &str, message: &str) -> String {
    match code.parse::<GatewayCode>() {
        Ok(GatewayCode::NotAuthorised) => "The background service did not accept the key of this \
            test. Restarting the background service fixes it."
            .to_owned(),
        Ok(GatewayCode::GatewayTokenUnavailable) => "The background service could not read the \
            key for apps when it started, so it turns every request away. Unlock the system key \
            store and restart the background service."
            .to_owned(),
        Ok(GatewayCode::HostForbidden) => "The background service turned the test away because \
            of the address it was sent to. Details are in the logs."
            .to_owned(),
        _ if message.is_empty() => {
            format!("The background service refused the test message ({code}).")
        }
        _ => message.to_owned(),
    }
}

/// What a model server said when it refused the sample prompt: its sentence when it said one (a
/// string, or the `message` of an error object), and its body as compact JSON only when it said
/// nothing else.
pub(crate) fn backend_words(said: &Value) -> String {
    match said {
        Value::String(sentence) => sentence.clone(),
        Value::Object(fields) => fields
            .get("message")
            .and_then(Value::as_str)
            .map_or_else(|| said.to_string(), str::to_owned),
        other => other.to_string(),
    }
}

/// The sample request as the public port's own tests drive it, over a real gateway: the model
/// the port serves, a prompt, and the key (or none) the test presents.
#[cfg(all(test, unix))]
pub(crate) fn over_port(
    port: u16,
    model: &str,
    prompt: &str,
    key: Option<&str>,
) -> Result<String, ProductError> {
    let target = SampleTarget {
        port,
        model: model.to_owned(),
    };
    request(
        &target,
        prompt,
        key.map(|text| GatewayKey::new(text.to_owned())).as_ref(),
    )
}

#[cfg(all(test, unix))]
mod key_tests;
#[cfg(all(test, unix))]
mod request_tests;
