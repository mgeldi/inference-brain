//! A launch whose engine refuses to snapshot its conversation sleeps cold instead of staying awake,
//! and a conversation save that fails on this side never blocks the model or its requests.
//!
//! A Strata build answered every `save` of a launch with a 500 ("conversation snapshot:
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
//! A save the engine answered but that this side could not keep (the export could not be read,
//! synced or published: an I/O error of the archive) is no refusal of the engine and is asked
//! again at the next launch. It must still not hold the card: the sleep it failed goes on cold the
//! same way (`sleep_cold_after_failed_save`), and a request whose conversation change needed that
//! save is served without the archive instead of being refused (`serve_without_archive`). Before,
//! one such failure (Windows refused to flush the export, os error 5) kept the model loaded and
//! answered every later request for it with a 409 carrying the OS text.
//!
//! Start at `Supervisor::sleep_cold_after_refusal`.

use super::events::EventSubject;
use super::hibernation::PreparedInference;
use super::{Supervisor, SupervisorError};
use crate::hibernation::{RememberedTarget, RestoreMode};
use crate::hibernation_policy::UnsupportedBackendPolicy;
use crate::prompt_cache::{CacheError, CacheLaunch};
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
    /// decides what the sleep becomes. `None` is a failure the engine did not refuse:
    /// `sleep_cold_after_failed_save` judges it.
    pub(super) fn sleep_cold_after_refusal(
        &mut self,
        target: &RememberedTarget,
    ) -> Option<RefusedSleep> {
        let cache = self
            .current_prompt_cache
            .clone()
            .filter(|cache| cache.snapshot_refusal().refused())?;
        self.learn_snapshot_refusal(&cache);
        Some(self.sleep_cold(target, "the engine refused to save the conversation"))
    }

    /// The sleep capture of `target` failed on this side of the engine — the archive could not
    /// keep the export, or the slot holds a conversation it never tracked: the sleep goes on cold
    /// for this launch, as a refused one does, but nothing is remembered, so the next launch is
    /// asked to save again. `None` for a failure that says the engine may be busy (its slot is
    /// processing, or its idleness cannot be proven) and for the engine's own answer to the save
    /// (`CacheError::Slot`: a busy slot, a write of its own that failed, no answer), which keep
    /// blocking the sleep as before and are asked again at the next one.
    pub(super) fn sleep_cold_after_failed_save(
        &mut self,
        target: &RememberedTarget,
        error: &SupervisorError,
    ) -> Option<RefusedSleep> {
        let this_side = match error {
            SupervisorError::Cache(cache) => !matches!(cache, CacheError::Slot(_)),
            SupervisorError::NativeSlotNoIdentity => true,
            _ => false,
        };
        if !this_side {
            return None;
        }
        Some(self.sleep_cold(
            target,
            &format!("the conversation could not be saved ({error})"),
        ))
    }

    /// The archive could not prepare a request's conversation (`error`, typically the save of
    /// the conversation it replaces): the live one is let go and the request is served without
    /// the archive, cold, instead of being refused. The next sleep finds no tracked conversation
    /// and sleeps cold.
    pub(super) fn serve_without_archive(&mut self, error: &CacheError) -> PreparedInference {
        if let Some(archive) = self.sleep.conversation_cache_mut() {
            archive.discard_live();
        }
        self.record_event(
            EventKind::ConversationCaptureUnrecorded,
            EventSeverity::Warn,
            format!(
                "the conversation could not be kept ({error}); the request is served without it"
            ),
            EventSubject::model(self.primary.model.clone()),
        );
        None
    }

    /// The sleep of `target` goes on without its conversation, `why` names the cause: the target
    /// becomes a cold reload, the live conversation is let go, and the policy's
    /// `unsupported_backend` decides whether the model sleeps or stays loaded.
    fn sleep_cold(&mut self, target: &RememberedTarget, why: &str) -> RefusedSleep {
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
                "{why}; {}",
                if keep {
                    "the policy keeps the model loaded"
                } else {
                    "the model sleeps without it and loads cold on the next request"
                }
            ),
            EventSubject::model(self.primary.model.clone()),
        );
        if keep {
            RefusedSleep::KeptLoaded
        } else {
            RefusedSleep::Cold(cold)
        }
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
