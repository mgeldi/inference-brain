//! The slot actions asked of a native engine, and a launch whose engine refused to snapshot.
//!
//! `post_slot_action` is the one request of a `save` or a `restore` (llama-server's
//! `POST /slots/0?action=…`). [`SnapshotRefusal`] is what one launch learned from a `save` the
//! engine answered and did not do (WIN-261: a Strata build answered every save of a launch with a
//! 500, "conversation snapshot: invalid K/V extent"): the launch keeps it in all its clones, so a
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

    /// Learn from a failed `save`: an engine that answered (a status other than `200`) ran the
    /// save and refused it; a request that got no answer says nothing about the engine.
    pub(crate) fn note(&self, error: &SlotCacheError) {
        if error.answered() {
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

    #[test]
    fn only_an_answered_save_marks_the_launch_and_every_clone_sees_it() {
        let refusal = SnapshotRefusal::default();
        let copy = refusal.clone();
        refusal.note(&SlotCacheError::Request(
            crate::http_lite::HttpError::Timeout,
        ));
        assert!(!copy.refused(), "no answer says nothing about the engine");
        refusal.note(&SlotCacheError::Http {
            status: "HTTP/1.0 500 Internal Server Error".into(),
        });
        assert!(copy.refused());
    }
}
