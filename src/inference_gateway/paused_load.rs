//! A request the loading pause turned away: who asked, and the note the owner is told by.
//!
//! The gate keeps the note and decides which refusal is worth telling (`hibernation::pause`); the
//! event log gets the same ones.

use super::ConnectionContext;
use super::error::GatewayError;
use crate::hibernation::AdmissionError;
use crate::telemetry::{EventKind, EventSeverity};
use hyper::header::{HeaderMap, USER_AGENT};

/// The longest name of a client that is shown: a header is the client's own text.
const CLIENT_CHARS_MAX: usize = 40;

/// What the client calls itself: its `User-Agent` up to the comment, printable and cut short.
/// `None` when it says nothing usable.
pub(super) fn client_of(headers: &HeaderMap) -> Option<String> {
    let said = headers.get(USER_AGENT)?.to_str().ok()?;
    let name = said.split('(').next().unwrap_or_default().trim();
    let name: String = name.chars().take(CLIENT_CHARS_MAX).collect();
    (!name.is_empty()).then_some(name)
}

/// Notes `error` when it is the refusal of the pause.
pub(super) fn note(error: &GatewayError, client: Option<String>, context: &ConnectionContext) {
    if !matches!(
        error,
        GatewayError::Admission(AdmissionError::LoadingPaused)
    ) {
        return;
    }
    let who = client.clone().unwrap_or_else(|| "a client".to_owned());
    if context.admission.note_refused_load(client) {
        context.notices.record(
            EventKind::GatewayLoadingPaused,
            EventSeverity::Info,
            format!("{who} asked for a model while model loading is paused; it was turned away"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::client_of;
    use hyper::header::{HeaderMap, HeaderValue, USER_AGENT};

    fn named(agent: &str) -> Option<String> {
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_str(agent).unwrap());
        client_of(&headers)
    }

    #[test]
    fn a_client_is_named_by_its_user_agent_cut_short() {
        assert_eq!(client_of(&HeaderMap::new()), None);
        assert_eq!(
            named("agent/1.2 (linux; x64)").as_deref(),
            Some("agent/1.2")
        );
        assert_eq!(named("(nothing but a comment)"), None);
        assert_eq!(named(&"x".repeat(200)).map(|name| name.len()), Some(40));
    }
}
