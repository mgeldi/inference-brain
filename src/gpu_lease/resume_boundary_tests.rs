//! The edges of the free-memory floor a resume waits for: a card that has exactly what the model
//! needs is ready, and one MiB less is not.
use super::*;

#[test]
fn free_memory_equal_to_the_need_counts_as_enough_and_starts_the_stability_window() {
    let t0 = Instant::now();
    let mut tracker = ResumeTracker::new(Mib::from(28_000), t0);
    let need = tracker.need_mib();
    assert_eq!(need, Mib::from(28_000 + RESUME_MARGIN_MIB));

    assert_eq!(tracker.observe(need, t0), ResumeDecision::Wait);
    assert_eq!(
        tracker.stable_for(t0 + Duration::from_secs(4)),
        Duration::from_secs(4),
        "the first sample at exactly the need opened the window"
    );
    assert_eq!(
        tracker.observe(need, t0 + STABLE_WINDOW),
        ResumeDecision::Launch,
        "free memory that stays at the need for the whole window is enough"
    );
}

#[test]
fn one_mib_under_the_need_is_not_enough_however_long_it_stays() {
    let t0 = Instant::now();
    let mut tracker = ResumeTracker::new(Mib::from(28_000), t0);
    let short = Mib::from(tracker.need_mib().get() - 1);

    assert_eq!(tracker.observe(short, t0), ResumeDecision::Wait);
    assert_eq!(
        tracker.observe(short, t0 + STABLE_WINDOW * 2),
        ResumeDecision::Wait
    );
    assert_eq!(
        tracker.stable_for(t0 + STABLE_WINDOW * 2),
        Duration::ZERO,
        "a sample under the need never opens the window"
    );
}

#[test]
fn dropping_from_the_need_to_one_mib_under_it_closes_the_window() {
    let t0 = Instant::now();
    let mut tracker = ResumeTracker::new(Mib::from(28_000), t0);
    let need = tracker.need_mib();

    tracker.observe(need, t0);
    tracker.observe(Mib::from(need.get() - 1), t0 + Duration::from_secs(5));

    assert_eq!(
        tracker.observe(need, t0 + STABLE_WINDOW),
        ResumeDecision::Wait,
        "the window starts again at the sample after the dip, not at the first one"
    );
    assert_eq!(
        tracker.observe(need, t0 + STABLE_WINDOW * 2),
        ResumeDecision::Launch,
        "a full window after the sample that reopened it"
    );
}
