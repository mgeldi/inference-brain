//! Book-keeping for clients that borrow the GPU from the supervisor.
//!
//! A lease unloads the primary model for as long as any holder keeps one, and the model
//! is reloaded once every lease has ended and the card has settled. This module is pure:
//! the supervisor feeds it time, free-memory samples and liveness answers.

use crate::units::{Mib, Pid};
use std::time::{Duration, Instant};

/// Maximum head room above the model's own footprint before a reload is attempted.
pub(crate) const RESUME_MARGIN_MIB: u64 = 1024;
/// Free memory has to hold this long before the model comes back.
pub(crate) const STABLE_WINDOW: Duration = Duration::from_secs(10);
/// Samples that differ by more than this restart the stability window.
pub(crate) const STABLE_TOLERANCE_MIB: u64 = 150;
/// A card that has not settled after this long is left alone.
pub(crate) const RESUME_DEADLINE: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct LeaseHolder {
    pub id: String,
    pub holder: String,
    pub pid: Pid,
    /// Start time of `pid`, so a reused pid does not keep a dead holder's lease alive.
    #[serde(skip)]
    pub start_time: Option<u64>,
    pub reason: Option<String>,
    pub since_ms: u64,
}

#[derive(Debug, Default)]
pub(crate) struct LeaseBook {
    next: u64,
    holders: Vec<LeaseHolder>,
}

/// Who asks to borrow the GPU, and why.
#[derive(Clone, Debug)]
pub(crate) struct NewLease {
    pub holder: String,
    pub pid: Pid,
    /// Start time of `pid`, so a reused pid does not keep a dead holder's lease alive.
    pub start_time: Option<u64>,
    pub reason: Option<String>,
}

impl LeaseBook {
    pub(crate) fn acquire(&mut self, lease: NewLease, now_ms: u64) -> String {
        let NewLease {
            holder,
            pid,
            start_time,
            reason,
        } = lease;
        self.next += 1;
        let id = format!("l{}", self.next);
        self.holders.push(LeaseHolder {
            id: id.clone(),
            holder,
            pid,
            start_time,
            reason,
            since_ms: now_ms,
        });
        id
    }

    pub(crate) fn release(&mut self, id: &str) -> bool {
        let before = self.holders.len();
        self.holders.retain(|holder| holder.id != id);
        self.holders.len() != before
    }

    /// Remove and return every holder `alive` says is gone.
    pub(crate) fn drain_gone(
        &mut self,
        alive: impl Fn(Pid, Option<u64>) -> bool,
    ) -> Vec<LeaseHolder> {
        let (keep, gone): (Vec<_>, Vec<_>) = self
            .holders
            .drain(..)
            .partition(|holder| alive(holder.pid, holder.start_time));
        self.holders = keep;
        gone
    }

    pub(crate) fn clear(&mut self) {
        self.holders.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.holders.is_empty()
    }

    pub(crate) fn first_holder(&self) -> Option<&LeaseHolder> {
        self.holders.first()
    }

    pub(crate) fn holders(&self) -> &[LeaseHolder] {
        &self.holders
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResumeDecision {
    Wait,
    Launch,
    GiveUp,
}

/// Model footprint and achievable reload threshold, preserved across GPU leases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResumeBudget {
    footprint_mib: Mib,
    need_mib: Mib,
}

impl ResumeBudget {
    pub(crate) fn new(footprint_mib: Mib, pre_stop_free_mib: Option<Mib>) -> Self {
        let margin = pre_stop_free_mib
            .map_or(RESUME_MARGIN_MIB, Mib::get)
            .min(RESUME_MARGIN_MIB);
        Self {
            footprint_mib,
            need_mib: Mib::from(footprint_mib.get().saturating_add(margin)),
        }
    }

    pub(crate) fn footprint_mib(self) -> Mib {
        self.footprint_mib
    }
}

/// Decides when a card that was lent out has settled enough to reload the model.
#[derive(Debug)]
pub(crate) struct ResumeTracker {
    budget: ResumeBudget,
    since: Instant,
    window: Vec<(Instant, Mib)>,
    last_free_mib: Option<Mib>,
}

impl ResumeTracker {
    pub(crate) fn new(footprint_mib: Mib, since: Instant) -> Self {
        Self {
            budget: ResumeBudget::new(footprint_mib, None),
            since,
            window: Vec::new(),
            last_free_mib: None,
        }
    }

    pub(crate) fn with_budget(budget: ResumeBudget, since: Instant) -> Self {
        let mut tracker = Self::new(budget.footprint_mib(), since);
        tracker.budget = budget;
        tracker
    }

    pub(crate) fn budget(&self) -> ResumeBudget {
        self.budget
    }

    pub(crate) fn need_mib(&self) -> Mib {
        self.budget.need_mib
    }

    pub(crate) fn last_free_mib(&self) -> Option<Mib> {
        self.last_free_mib
    }

    pub(crate) fn stable_for(&self, now: Instant) -> Duration {
        self.window
            .first()
            .map(|(at, _)| now.saturating_duration_since(*at))
            .unwrap_or_default()
    }

    pub(crate) fn observe(&mut self, free_mib: Mib, now: Instant) -> ResumeDecision {
        self.last_free_mib = Some(free_mib);
        if now.saturating_duration_since(self.since) > RESUME_DEADLINE {
            return ResumeDecision::GiveUp;
        }
        if free_mib < self.need_mib() {
            self.window.clear();
            return ResumeDecision::Wait;
        }
        match self.window.first().map(|(_, anchor)| *anchor) {
            Some(anchor) if anchor.get().abs_diff(free_mib.get()) > STABLE_TOLERANCE_MIB => {
                self.window.clear();
                self.window.push((now, free_mib));
            }
            _ => self.window.push((now, free_mib)),
        }
        if self.stable_for(now) >= STABLE_WINDOW {
            ResumeDecision::Launch
        } else {
            ResumeDecision::Wait
        }
    }
}

/// Whether the process that took a lease still runs.
pub(crate) fn holder_alive(pid: Pid, start_time: Option<u64>) -> bool {
    #[cfg(windows)]
    if !crate::platform::process::alive(pid) {
        return false;
    }
    match (crate::platform::process::birth(pid), start_time) {
        (Some(now), Some(then)) => now == then,
        (Some(_), None) => true,
        (None, _) => false,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn lease(holder: &str, pid: u32, start_time: u64, reason: Option<&str>) -> NewLease {
        NewLease {
            holder: holder.into(),
            pid: Pid::from(pid),
            start_time: Some(start_time),
            reason: reason.map(Into::into),
        }
    }

    #[test]
    fn resume_budget_caps_margin_without_reducing_footprint() {
        for (headroom, margin) in [
            (None, 1024),
            (Some(2000), 1024),
            (Some(256), 256),
            (Some(0), 0),
        ] {
            let budget = ResumeBudget::new(Mib::from(31_000), headroom.map(Mib::from));
            let t0 = Instant::now();
            let mut tracker = ResumeTracker::with_budget(budget, t0);
            assert_eq!(tracker.budget().footprint_mib(), Mib::from(31_000));
            assert_eq!(tracker.need_mib(), Mib::from(31_000 + margin));
            assert_eq!(tracker.observe(Mib::from(30_999), t0), ResumeDecision::Wait);
            assert_eq!(
                tracker.observe(Mib::from(30_999), t0 + STABLE_WINDOW),
                ResumeDecision::Wait
            );
        }
        assert_eq!(
            ResumeBudget::new(Mib::from(u64::MAX), None).need_mib,
            Mib::from(u64::MAX)
        );
    }
    #[test]
    fn book_hands_out_ids_and_releases_them() {
        let mut book = LeaseBook::default();
        let a = book.acquire(lease("a", 10, 1, None), 0);
        let b = book.acquire(lease("b", 11, 2, Some("render")), 5);
        assert_ne!(a, b);
        assert!(book.release(&a));
        assert!(!book.release(&a));
        assert_eq!(book.holders().len(), 1);
        assert_eq!(book.first_holder().unwrap().holder, "b");
    }

    #[test]
    fn gone_holders_are_drained() {
        let mut book = LeaseBook::default();
        book.acquire(lease("a", 10, 1, None), 0);
        book.acquire(lease("b", 11, 2, None), 0);
        let gone = book.drain_gone(|pid, _| pid == Pid::from(11));
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].holder, "a");
        assert_eq!(book.holders().len(), 1);
    }

    #[test]
    fn resume_waits_for_enough_free_memory_that_stays_stable() {
        let t0 = Instant::now();
        let mut tracker = ResumeTracker::new(Mib::from(28_000), t0);
        let need = 28_000 + RESUME_MARGIN_MIB;
        assert_eq!(tracker.need_mib(), Mib::from(need));
        assert_eq!(
            tracker.observe(Mib::from(need - 1), t0),
            ResumeDecision::Wait
        );
        assert_eq!(
            tracker.observe(Mib::from(need + 100), t0 + Duration::from_secs(1)),
            ResumeDecision::Wait
        );
        assert_eq!(
            tracker.observe(Mib::from(need + 120), t0 + Duration::from_secs(6)),
            ResumeDecision::Wait
        );
        assert_eq!(
            tracker.observe(Mib::from(need + 90), t0 + Duration::from_secs(11)),
            ResumeDecision::Launch
        );
    }

    #[test]
    fn a_drop_restarts_the_stability_window() {
        let t0 = Instant::now();
        let mut tracker = ResumeTracker::new(Mib::from(1_000), t0);
        let need = 1_000 + RESUME_MARGIN_MIB;
        tracker.observe(Mib::from(need + 500), t0);
        // moved 400 MiB: the window starts again here
        tracker.observe(Mib::from(need + 100), t0 + Duration::from_secs(5));
        assert_eq!(
            tracker.observe(Mib::from(need + 100), t0 + Duration::from_secs(11)),
            ResumeDecision::Wait
        );
        assert_eq!(
            tracker.observe(Mib::from(need + 100), t0 + Duration::from_secs(16)),
            ResumeDecision::Launch
        );
    }

    #[test]
    fn resume_gives_up_after_the_deadline() {
        let t0 = Instant::now();
        let mut tracker = ResumeTracker::new(Mib::from(90_000), t0);
        assert_eq!(
            tracker.observe(
                Mib::from(1_000),
                t0 + RESUME_DEADLINE + Duration::from_secs(1)
            ),
            ResumeDecision::GiveUp
        );
    }

    #[test]
    fn a_reused_pid_counts_as_gone() {
        let me = std::process::id();
        let start = crate::platform::process::birth(Pid::from(me)).unwrap();
        assert!(holder_alive(Pid::from(me), Some(start)));
        assert!(!holder_alive(Pid::from(me), Some(start + 1)));
        assert!(holder_alive(Pid::from(me), None));
        assert!(!holder_alive(Pid::from(u32::MAX - 1), None));
    }
}

#[cfg(all(test, unix))]
mod resume_boundary_tests;
