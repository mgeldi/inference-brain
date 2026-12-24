//! The operator's pause on model loads, as the gate keeps it, and the requests it turned away.
//!
//! A program that keeps asking for a model while loads are paused gets a refusal each time. The
//! owner hears of it once, and again at most every [`TELL_AGAIN_AFTER`]: the count of the refusals
//! worth telling is part of the status ([`RefusedLoadDto::number`]), and a client of the status
//! tells the owner when it moves.

use super::{Hibernation, Phase, State};
use crate::protocol::status::RefusedLoadDto;
use crate::sync::LockExt;
use std::time::Duration;

/// How long a refused request stays quiet after one the owner was told of.
const TELL_AGAIN_AFTER: Duration = Duration::from_secs(300);

/// The refusals of the standing pause. `told` counts on across pauses, so that two pauses never
/// state the same number; the rest ends with the pause.
#[derive(Debug, Default)]
pub(super) struct RefusedLoads {
    told: u64,
    last: Option<(Duration, RefusedLoadDto)>,
}

impl Hibernation {
    pub(crate) fn model_loading_paused(&self) -> bool {
        self.shared.lock_recover().model_loading_paused
    }

    /// Called under the supervisor lock. A queued wake that has claimed the
    /// gate but has yet to spawn loses its authority and leaves the target parked.
    pub(crate) fn set_model_loading_paused(
        &self,
        paused: bool,
        primary: Option<crate::units::Pid>,
    ) {
        let mut state = self.shared.lock_recover();
        if state.model_loading_paused != paused {
            state.refused_loads.last = None;
        }
        state.model_loading_paused = paused;
        if paused && primary.is_none() && state.phase == Phase::Waking {
            state.phase = Phase::Sleeping;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    /// Notes a request the pause turned away; `client` is what the program calls itself. Answers
    /// whether the owner is to be told of it. A pause that ended meanwhile has nothing to tell.
    pub(crate) fn note_refused_load(&self, client: Option<String>) -> bool {
        let now = (self.clock)();
        let mut state = self.shared.lock_recover();
        state.model_loading_paused && state.refused_loads.note(client, now)
    }

    /// The last refusal worth telling, while the pause that made it stands.
    pub(crate) fn refused_load(&self) -> Option<RefusedLoadDto> {
        let state: &State = &self.shared.lock_recover();
        let (_, refused) = state.refused_loads.last.as_ref()?;
        Some(refused.clone())
    }
}

impl RefusedLoads {
    fn note(&mut self, client: Option<String>, now: Duration) -> bool {
        let quiet = (self.last.as_ref())
            .is_some_and(|(told, _)| now.saturating_sub(*told) < TELL_AGAIN_AFTER);
        if quiet {
            return false;
        }
        self.told = self.told.saturating_add(1);
        let number = self.told;
        self.last = Some((now, RefusedLoadDto { number, client }));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_request_is_told_once_until_the_quiet_time_is_over() {
        let mut refused = RefusedLoads::default();
        let at = Duration::from_secs;

        assert!(refused.note(Some("agent/1".into()), at(10)));
        assert!(!refused.note(Some("other/2".into()), at(309)));
        assert!(refused.note(None, at(310)));

        let (_, last) = refused.last.expect("a refusal was told");
        assert_eq!((last.number, last.client), (2, None));
    }

    #[test]
    fn the_end_of_a_pause_forgets_its_refusals_and_a_new_pause_counts_on() {
        let gate = Hibernation::new(crate::hibernation_policy::HibernationPolicy::default());
        assert!(!gate.note_refused_load(None), "no pause, nothing to tell");

        gate.set_model_loading_paused(true, None);
        assert!(gate.note_refused_load(None));
        gate.set_model_loading_paused(true, None);
        assert_eq!(gate.refused_load().map(|refused| refused.number), Some(1));

        gate.set_model_loading_paused(false, None);
        assert_eq!(gate.refused_load(), None);
        gate.set_model_loading_paused(true, None);
        assert!(gate.note_refused_load(None));
        assert_eq!(gate.refused_load().map(|refused| refused.number), Some(2));
    }
}
