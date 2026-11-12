//! The two vocabularies of the hibernation state that the code branches on: how a remembered
//! model comes back, and why admission is blocked.
//!
//! Both have a text that `/status` carries (`hibernation.restore_mode`, `hibernation.blocked_reason`)
//! and that the gateway answers a refused request with; the `Display` and `as_str` words are those
//! texts, byte for byte.

use std::fmt;

/// How a remembered model comes back after the idle unload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RestoreMode {
    /// Nothing is remembered to restore: the target stands for a launch that is still loading.
    None,
    /// The conversation is exported into the archive before the unload and restored on wake.
    NativeCache,
    /// The backend can export but this launch cannot: sleeping is not offered. It reads as
    /// [`Self::None`] on the status document.
    UnavailableNativeCache,
    /// The model loads again from scratch.
    ColdReload,
}

impl RestoreMode {
    /// The word of the status document: [`Self::UnavailableNativeCache`] is reported as `none`.
    pub(crate) const fn reported(self) -> &'static str {
        match self {
            Self::None | Self::UnavailableNativeCache => "none",
            Self::NativeCache => "native_cache",
            Self::ColdReload => "cold_reload",
        }
    }

    /// Whether the model may go to sleep at all.
    pub(crate) const fn can_sleep(self) -> bool {
        matches!(self, Self::NativeCache | Self::ColdReload)
    }
}

impl fmt::Display for RestoreMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnavailableNativeCache => "unavailable_native_cache",
            other => other.reported(),
        })
    }
}

/// Why inference is not admitted, or why sleeping is held off: the note admission keeps.
///
/// The reasons the code recognizes are variants. Anything else a lifecycle step has to say (a
/// failed wake, a capture that could not be proven idle) is [`Self::Other`] and is only ever
/// shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BlockReason {
    /// The operator unloaded the model.
    ManuallyUnloaded,
    /// A manual unload has fenced admission and has not finished (or been rolled back).
    ManualUnloadReserved,
    /// A routed request is switching this endpoint to the model it named: admission is fenced for
    /// the length of the switch, and the words are the 503 `message` and `/status.blocked_reason`.
    Switching {
        model: String,
    },
    /// A GPU lease is held.
    GpuLeaseActive,
    /// The daemon is going down.
    ShuttingDown,
    /// The running launch did not become ready in its time. The backend is not stopped, and the
    /// endpoint serves it again once it becomes ready after all (`Hibernation::mark_ready`).
    StartupFailed,
    Other(String),
}

impl fmt::Display for BlockReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ManuallyUnloaded => f.write_str("manually unloaded"),
            Self::ManualUnloadReserved => f.write_str("manual unload reserved"),
            Self::Switching { model } => write!(f, "the model is switching to {model}"),
            Self::GpuLeaseActive => f.write_str("GPU lease is active"),
            Self::ShuttingDown => f.write_str("daemon shutting down"),
            Self::StartupFailed => f.write_str(
                "backend startup failed; it is served if it still becomes ready, else start it again",
            ),
            Self::Other(text) => f.write_str(text),
        }
    }
}

impl From<String> for BlockReason {
    fn from(text: String) -> Self {
        Self::Other(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restore_mode_reports_the_word_the_status_has_always_carried() {
        for (mode, reported, shown, sleeps) in [
            (RestoreMode::None, "none", "none", false),
            (
                RestoreMode::NativeCache,
                "native_cache",
                "native_cache",
                true,
            ),
            (
                RestoreMode::UnavailableNativeCache,
                "none",
                "unavailable_native_cache",
                false,
            ),
            (RestoreMode::ColdReload, "cold_reload", "cold_reload", true),
        ] {
            assert_eq!(mode.reported(), reported, "{mode}");
            assert_eq!(mode.to_string(), shown);
            assert_eq!(mode.can_sleep(), sleeps, "{mode}");
        }
    }

    #[test]
    fn a_block_reason_is_the_text_admission_answers_with() {
        for (reason, text) in [
            (BlockReason::ManuallyUnloaded, "manually unloaded"),
            (BlockReason::ManualUnloadReserved, "manual unload reserved"),
            (
                BlockReason::Switching {
                    model: "beta".to_owned(),
                },
                "the model is switching to beta",
            ),
            (BlockReason::GpuLeaseActive, "GPU lease is active"),
            (BlockReason::ShuttingDown, "daemon shutting down"),
            (BlockReason::from("why".to_owned()), "why"),
        ] {
            assert_eq!(reason.to_string(), text);
        }
    }

    #[test]
    fn free_text_that_reads_like_a_known_reason_is_still_only_text() {
        // A step that says "manually unloaded" in its own words does not own the unload.
        let imitation = BlockReason::from("manually unloaded".to_owned());

        assert_ne!(imitation, BlockReason::ManuallyUnloaded);
        assert_eq!(
            imitation.to_string(),
            BlockReason::ManuallyUnloaded.to_string()
        );
    }
}
