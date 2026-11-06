//! The speed between two samples of a slot, whichever counter is asked.

use super::data::rate;
use super::*;

fn sample(n_decoded: u64, n_prompt_tokens_processed: u64, sampled_at: Instant) -> SlotSample {
    SlotSample {
        id: 0,
        task: Some(7),
        is_processing: true,
        n_prompt_tokens_processed,
        n_decoded,
        sampled_at,
    }
}

#[test]
fn rate_matches_both_counters() {
    let start = Instant::now();
    let previous = sample(10, 100, start);
    let current = sample(70, 500, start + Duration::from_secs(2));

    // The same two samples give a different speed for each counter the caller names.
    assert_eq!(rate(&current, &previous, |slot| slot.n_decoded), Some(30.0));
    assert_eq!(
        rate(&current, &previous, |slot| slot.n_prompt_tokens_processed),
        Some(200.0)
    );
    // A counter that did not move is a speed of zero, not a missing one.
    let idle = sample(10, 500, start + Duration::from_secs(2));
    assert_eq!(rate(&idle, &previous, |slot| slot.n_decoded), Some(0.0));
}

#[test]
fn rate_is_none_when_the_samples_cannot_be_compared() {
    let start = Instant::now();
    let earlier = sample(10, 100, start);
    let later = sample(70, 500, start + Duration::from_secs(2));

    for counter in [
        (|slot: &SlotSample| slot.n_decoded) as fn(&SlotSample) -> u64,
        |slot| slot.n_prompt_tokens_processed,
    ] {
        // The later sample as the older one: time runs backwards and the counter falls.
        assert_eq!(rate(&earlier, &later, counter), None);
        // No time between the two.
        let same_moment = sample(70, 500, start);
        assert_eq!(rate(&same_moment, &earlier, counter), None);
    }
    // A counter that fell while time moved on (a new task in the slot).
    let restarted = sample(3, 20, start + Duration::from_secs(4));
    assert_eq!(rate(&restarted, &later, |slot| slot.n_decoded), None);
    assert_eq!(
        rate(&restarted, &later, |slot| slot.n_prompt_tokens_processed),
        None
    );
}
