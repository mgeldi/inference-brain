//! A launch whose engine refuses to snapshot its conversation sleeps cold instead of staying awake.
//!
//! WIN-261: a Strata build answered every `save` of a launch with a 500 ("conversation snapshot:
//! invalid K/V extent"). The sleep capture failed, the model stayed loaded with its memory and the
//! idle timer started over, so it never slept; every switch away asked again and failed again. The
//! request is the engine's documented one (`POST /slots/0?action=save {"filename": …}`, one slot),
//! so the refusal is the engine's, and what the product decides is what follows from it:
//!
//! * the launch's [`crate::prompt_cache::SnapshotRefusal`] is set by the save that was refused, and
//!   the identity of its command is remembered for the daemon's life (`SleepState`), so neither the
//!   launch nor a later launch of the same command is asked again, at a sleep or a switch away;
//! * the sleep that was refused goes on as the sleep of a backend without an exporter: the
//!   remembered target becomes a cold reload, and the policy's `unsupported_backend` decides —
//!   `unload` (the default) parks the model and the next request loads it cold, `keep_loaded`
//!   keeps it loaded and the status says why.
//!
//! Start at `Supervisor::sleep_cold_after_refusal`.

use super::Supervisor;
use super::events::EventSubject;
use crate::hibernation::{RememberedTarget, RestoreMode};
use crate::hibernation_policy::UnsupportedBackendPolicy;
use crate::prompt_cache::CacheLaunch;
use crate::telemetry::{EventKind, EventSeverity};

/// What a sleep the engine refused to snapshot becomes.
pub(super) enum RefusedSleep {
    /// The model sleeps without its conversation and loads cold on the next request.
    Cold(RememberedTarget),
    /// The policy keeps a backend without an exporter loaded: it stays awake, and says why.
    KeptLoaded,
}

/// The status's words for a model the policy keeps loaded because its engine cannot save.
const KEPT_LOADED: &str =
    "the engine cannot save this model's conversation; the policy keeps it loaded";

impl Supervisor {
    /// A launch about to start whose command's engine refused a snapshot before is told so, and
    /// no save is asked of it.
    pub(super) fn apply_snapshot_refusal(&self, cache: &CacheLaunch) {
        if self.sleep.snapshot_refused(cache.identity()) {
            cache.snapshot_refusal().refuse();
        }
    }

    /// Remember a refusal the launch `cache` learned from a save, for the next launch of its
    /// command.
    pub(super) fn learn_snapshot_refusal(&mut self, cache: &CacheLaunch) {
        if cache.snapshot_refusal().refused() {
            self.sleep.remember_snapshot_refusal(cache.identity());
        }
    }

    /// The sleep capture of `target` failed: when the engine refused the snapshot, the launch is
    /// remembered as one that is not asked again, the target becomes a cold reload and the policy
    /// decides what the sleep becomes. `None` is a failure the engine did not answer, which keeps
    /// blocking the sleep as before.
    pub(super) fn sleep_cold_after_refusal(
        &mut self,
        target: &RememberedTarget,
    ) -> Option<RefusedSleep> {
        let cache = self
            .current_prompt_cache
            .clone()
            .filter(|cache| cache.snapshot_refusal().refused())?;
        self.learn_snapshot_refusal(&cache);
        let cold = RememberedTarget {
            restore_mode: RestoreMode::ColdReload,
            ..target.clone()
        };
        self.sleep.retarget(cold.clone());
        if let Some(archive) = self.sleep.conversation_cache_mut() {
            archive.discard_live();
        }
        let keep = self.sleep.admission().policy().unsupported_backend
            == UnsupportedBackendPolicy::KeepLoaded;
        self.record_event(
            EventKind::ConversationCaptureUnrecorded,
            EventSeverity::Warn,
            format!(
                "the engine refused to save the conversation; {}",
                if keep {
                    "the policy keeps the model loaded"
                } else {
                    "the model sleeps without it and loads cold on the next request"
                }
            ),
            EventSubject::model(self.primary.model.clone()),
        );
        Some(if keep {
            RefusedSleep::KeptLoaded
        } else {
            RefusedSleep::Cold(cold)
        })
    }

    /// Carry out what a refused sleep became.
    pub(super) fn settle_refused_capture(&mut self, after: RefusedSleep) {
        match after {
            RefusedSleep::Cold(cold) => {
                // Nothing of the conversation is kept, so the wake has nothing to restore.
                self.sleep.mark_captured_without_context();
                self.sleep_after_capture(cold);
            }
            RefusedSleep::KeptLoaded => self.sleep.capture_failed(KEPT_LOADED.into()),
        }
    }
}
