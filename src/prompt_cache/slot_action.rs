//! The slot actions asked of a native engine, and a launch whose engine refused to snapshot.
//!
//! `post_slot_action` is the one request of a `save` or a `restore` (llama-server's
//! `POST /slots/0?action=…`). [`SnapshotRefusal`] is what one launch learned from a `save` the
//! engine answered in words that say it cannot snapshot (WIN-261: a Strata build answered every
//! save of a launch with a 500, "conversation snapshot: invalid K/V extent"; a llama-server
//! without a slot directory answers 501): the launch keeps it in all its clones, so a
//! later save of the same launch, at a sleep or a switch away, is not asked again, and the
//! supervisor carries it to the next launch of the same command. Start at
//! [`SnapshotRefusal::note`].

use super::{MAX_RESPONSE_BYTES, SLOT_ID, SlotCacheError};
use crate::units::Port;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Why a save is not asked, as the outcome of a launch whose engine refused one says it.
pub(crate) const SNAPSHOT_REFUSED: &str =
    "the engine refused to save this launch's conversation; it reloads cold";

/// Whether the engine of one launch refused a snapshot. Shared by every clone of the launch: the
/// copy the supervisor keeps sees what a capture on another copy learned.
#[derive(Clone, Debug, Default)]
pub(crate) struct SnapshotRefusal(Arc<AtomicBool>);

impl SnapshotRefusal {
    /// The engine refused a snapshot of this launch.
    pub(crate) fn refused(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Mark the launch as one whose engine refuses snapshots: no save is asked of it again.
    pub(crate) fn refuse(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Learn from a failed `save`: only an answer that says the engine cannot snapshot
    /// (`SlotCacheError::cannot_snapshot`) marks the launch. A busy slot, a bad request or a write
    /// that failed (a full disk) is one save that failed and is asked again next time, and a
    /// request that got no answer says nothing about the engine.
    pub(crate) fn note(&self, error: &SlotCacheError) {
        if error.cannot_snapshot() {
            self.refuse();
        }
    }
}

/// Where a save is sent: the port of the engine, and the refusal of the launch it belongs to,
/// when the caller keeps one.
#[derive(Clone, Copy)]
pub(crate) struct SlotTarget<'a> {
    pub(crate) port: Port,
    pub(crate) refusal: Option<&'a SnapshotRefusal>,
}

impl SlotTarget<'_> {
    /// A target with no launch to tell of a refusal.
    #[cfg(all(test, unix))]
    pub(crate) fn bare(port: Port) -> Self {
        SlotTarget {
            port,
            refusal: None,
        }
    }

    /// Learn from a failed save of this target.
    pub(crate) fn note(&self, error: &SlotCacheError) {
        if let Some(refusal) = self.refusal {
            refusal.note(error);
        }
    }
}

/// One slot action of the engine on `port`: its JSON answer, or why it has none.
pub(crate) fn post_slot_action(
    port: Port,
    action: &str,
    body: &str,
    timeout: Duration,
) -> Result<serde_json::Value, SlotCacheError> {
    let reply = crate::backend_http::post_json(
        port,
        &format!("/slots/{SLOT_ID}?action={action}"),
        body.as_bytes(),
        &crate::http_lite::Limits::new(timeout, MAX_RESPONSE_BYTES),
    )?;
    let payload = reply.text()?;
    serde_json::from_str::<serde_json::Value>(payload.trim()).map_err(|source| {
        SlotCacheError::UnreadableJson {
            action: action.to_owned(),
            source,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::http_lite::{HttpError, StatusReply};

    fn answer(code: u16, body: &str) -> SlotCacheError {
        SlotCacheError::from(HttpError::Status(StatusReply {
            code,
            status_line: format!("HTTP/1.1 {code} Status"),
            body: body.to_owned(),
        }))
    }

    #[test]
    fn only_an_answer_that_the_engine_cannot_snapshot_marks_the_launch_and_every_clone_sees_it() {
        let refusal = SnapshotRefusal::default();
        let copy = refusal.clone();
        refusal.note(&SlotCacheError::Request(HttpError::Timeout));
        assert!(!copy.refused(), "no answer says nothing about the engine");
        refusal.note(&answer(
            500,
            r#"{"error":{"message":"conversation snapshot: invalid K/V extent"}}"#,
        ));
        assert!(copy.refused());
    }

    /// A save that failed once is asked again: a busy slot, a bad request, a write that failed
    /// (the disk was full) and an I/O failure before an answer. Not supported (501, 404) and the
    /// snapshot builder's 500 say the engine cannot snapshot.
    #[test]
    fn a_failed_save_is_retried_and_an_engine_that_cannot_snapshot_is_not() {
        for retried in [
            answer(503, r#"{"error":{"message":"slot is busy"}}"#),
            answer(400, r#"{"error":{"message":"invalid filename"}}"#),
            answer(500, r#"{"error":{"message":"failed to save slot"}}"#),
            SlotCacheError::Request(HttpError::Connect("refused".into())),
        ] {
            let refusal = SnapshotRefusal::default();
            refusal.note(&retried);
            assert!(!refusal.refused(), "{retried:?}");
        }
        for refused in [
            answer(
                501,
                r#"{"error":{"message":"This server does not support slots action"}}"#,
            ),
            answer(404, "Not Found"),
            answer(
                500,
                r#"{"error":{"message":"conversation snapshot: invalid K/V extent"}}"#,
            ),
        ] {
            let refusal = SnapshotRefusal::default();
            refusal.note(&refused);
            assert!(refusal.refused(), "{refused:?}");
        }
    }
}
