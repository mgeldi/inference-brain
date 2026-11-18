//! The line an engine prints when it refuses to start, as data per kind.
//!
//! An engine whose start cannot go on says so in a line of its own and then ends with a status
//! (Basalt: `[server] error: qwen35: 4 session(s) of 65536 cells need 11931 MiB, 13677 MiB are
//! free; lower --max-context or --parallel`, exit 1). Without this table the daemon sees only the
//! exit, so the status reads `startup.last_error = null` and the event log says "unexpected exit".
//! A kind that declares a prefix has the text behind it carried as the reason of the start that
//! failed (`readiness::StartupProgress::observe_refusal`), into `startup.last_error` and into the
//! events of the exit. A kind that declares none keeps its behaviour: the exit is all there is.
//!
//! The match below is exhaustive on purpose: a new kind states `None` or its prefix.
//!
//! A leaf of the catalog, like the rest of `backend_kind`.

use super::BackendKind;

/// The longest reason carried, in characters. An engine's refusal is one line of a sentence or two;
/// a line past this is cut, so a status document never carries a runaway log line.
pub(crate) const MAX_REASON_CHARS: usize = 400;

impl BackendKind {
    /// What a line of this engine's output starts with when it is the engine's refusal of a start,
    /// `None` for an engine whose refusals have no such line.
    pub(crate) const fn refusal_prefix(self) -> Option<&'static str> {
        match self {
            Self::Basalt => Some(super::basalt::REFUSAL_PREFIX),
            Self::LlamaCpp
            | Self::Vllm
            | Self::NInfer
            | Self::FreeToken
            | Self::Strata
            | Self::PolyStrata
            | Self::Edge0 => None,
        }
    }
}

/// The reason `line` states when it is a refusal behind `prefix`: the text after the prefix, with
/// its edges trimmed, each control character a space, and at most [`MAX_REASON_CHARS`] characters.
/// `None` for a line that does not start with the prefix (leading blanks aside) and for a refusal
/// with no text behind it.
pub(crate) fn refusal_reason(prefix: &str, line: &str) -> Option<String> {
    let text = line.trim_start().strip_prefix(prefix)?;
    let reason: String = text
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_REASON_CHARS)
        .collect();
    let reason = reason.trim_end().to_owned();
    (!reason.is_empty()).then_some(reason)
}
