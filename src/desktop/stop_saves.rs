//! What a Quit does about a model's memory, read from the newest dashboard.
//!
//! The window's "Stopping" state used to say that "the model's memory is saved first" for every
//! Quit, including one with no model running and one on a backend that has no way to save
//! anything. A person who looked at a stop of eight seconds with nothing to save was told a
//! story. The sentence is now a fact the shell reads here and puts in the progress event: it is
//! said only when a save will happen.
//!
//! A save happens when all of these hold, and each is read from the dashboard:
//!
//! - the daemon runs a model that reached `ready` and no switch, start or stop is in flight
//!   (`StatusDto::is_loading`): a model that is still loading has no state worth keeping
//!   (`Supervisor::save_prompt_cache` skips it), and a switch names its target in `model`;
//! - the catalog row of that model keeps its prompt cache (`prompt_cache_enabled`: the setting,
//!   the row's own consent and the backend's capability, `Config::prompt_cache_enabled`, the one
//!   place that is decided);
//! - the launch is one slot: a launch that states more than one is a worker pool, and
//!   `docs/hibernation.md` says it is never snapshotted.
//!
//! The row describes the default launch of the model, as every row does, and a catalog edited
//! since the model started can differ from the launch that runs: the answer is the dashboard's, and
//! it is checked against the daemon only by the stop itself.
//!
//! A shell that leaves the daemon alone (`--attach-only`) saves nothing and shows no stop at all:
//! [`StopKind::LeavesDaemon`].

use super::dashboard::DashboardView;
use crate::protocol::models::{ModelRowDto, ModelsDto};
use crate::protocol::status::ProcessState;

/// What a Quit does, told to the window before the stop begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopKind {
    /// The daemon is asked to stop, and a model's state is saved first.
    SavesMemory,
    /// The daemon is asked to stop, and there is no state to save (or none that is known to be).
    Plain,
    /// The daemon is left alone: only this app ends. A core that attaches only
    /// (`DesktopOptions::attach_only`) never starts, stops or touches a daemon of the user's, so
    /// its Quit has no stop to show and says nothing about a service shutting down.
    LeavesDaemon,
}

impl StopKind {
    /// The kind of a stop that waits at most `bound`. A zero bound is the Force stop, which asks
    /// of nothing and so saves nothing; it does not change a Quit that leaves the daemon alone.
    #[must_use]
    pub fn within(self, bound: std::time::Duration) -> Self {
        match self {
            Self::SavesMemory if bound.is_zero() => Self::Plain,
            other => other,
        }
    }

    /// What the window is told each second of the stop: whether it saves a model's memory, and
    /// nothing at all for a stop that leaves the daemon alone.
    #[must_use]
    pub const fn progress(self) -> Option<bool> {
        match self {
            Self::SavesMemory => Some(true),
            Self::Plain => Some(false),
            Self::LeavesDaemon => None,
        }
    }
}

/// Whether a stop of the daemon that `view` shows has a model's state to save. `None` (no
/// dashboard yet) is no.
pub(crate) fn stop_saves_state(view: Option<&DashboardView>) -> bool {
    let Some(status) = view.and_then(DashboardView::status) else {
        return false;
    };
    let serving = status.state == ProcessState::Running && !status.is_loading();
    let Some(model) = status.model.as_ref().filter(|_| serving) else {
        return false;
    };
    let Some(models) = view
        .and_then(|view| view.component("models"))
        .and_then(|part| serde_json::from_value::<ModelsDto>(part).ok())
    else {
        return false;
    };
    models
        .models
        .iter()
        .find(|row| row.key == *model)
        .is_some_and(row_can_save)
}

/// Whether the launch of `row` is one whose state a stop saves.
fn row_can_save(row: &ModelRowDto) -> bool {
    row.prompt_cache_enabled && row.parallel_slots.is_none_or(|slots| slots <= 1)
}
