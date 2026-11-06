//! The rate limit of the routed switch, beside the dwell and the backoff (R-M3-38, R-M3-46).
//!
//! The dwell holds a switch away from a model that just became ready, and the backoff refuses
//! a target whose last switch failed; neither bounds how many switches a gateway **starts** in
//! a minute. Every routed switch is a stop and a load of the card — tens of seconds of the
//! endpoint's life (the throughput rule of `docs/operation.md`) — and a client that flips
//! models on every request is a switch on every request. `[settings].gateway_switch_max_per_minute`
//! (default 6, `0` is no limit) caps the starts: a routed request that would begin a switch
//! beyond the cap is answered 503 `switch_rate_limited` with a `Retry-After` of the seconds
//! until the oldest start in the window leaves it — **rounded up** (M-2), at least 1.
//!
//! **What the window counts is a switch attempt that starts, once each** (R-M3-46), not a round
//! of one and not an answer of the host. One operation, [`SwitchLimit::reserve`], checks and
//! records under a single lock: the leader that opens a fresh attempt asks for a place, and two
//! leaders at two endpoints cannot both read the same count and pass (I-2). The place is a guard,
//! [`Place`], and it belongs to the **attempt**, not to a round: the leader carries it into its
//! one host call, a round the host answered `Waiting` to hands it back to that leader (N-m1: the
//! give-back is the attempt's to make on **any** round), the answer that **moved the endpoint
//! keeps** it for the window, and every answer that started nothing gives it back — by
//! [`Place::release`], or by the guard's `Drop`, which is why every early return of the switch
//! flow gives it back: the dwell, a state of the gate (a lease, a stop), a preflight refusal, a
//! credential the keyring would not give (N-m2), a row the host cannot start, a mode it applies
//! not, `Served`, a leader that walked away before its host call. A request refused at `reserve`
//! fences nothing and starts nothing.
//!
//! A place the attempt **holds** — its leader draining to quiet, its rounds standing at the host
//! — stands in the window exactly like a kept one: the cap counts it, and the `Retry-After` a
//! refusal names is computed from the oldest entry of either kind (N-m3). That is what "reserve
//! when the attempt opens" implies: a leader that spends the whole of `switch_wait` in its drain
//! is the window's for that minute, and every later attempt reads the hint of its age. The other
//! side of the same entry: a `reserve` prunes what is older than the window, so an attempt that
//! outlives the width of the window — a drain plus rounds that ran past 60 s — loses its entry
//! before its own answer settles, and a `Switched` after that keeps nothing (N-m4: a few seconds
//! at the far end of the window can forget a start that old; nothing leaks, and no place is
//! double-counted).
//!
//! The window is the gateway's own: one ledger of switch-start instants, shared by every
//! endpoint, a leaf lock taken for one statement and never across an `.await`
//! (`inference_gateway`'s header).

use crate::sync::LockExt;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The width of the window: the "per minute" of the setting's name.
const WINDOW: Duration = Duration::from_secs(60);
/// The floor of the hint: the oldest start leaves the window a moment ago and the next slot
/// opens within a second; a client is never asked to wait zero.
const MIN_RETRY_SECS: u32 = 1;

/// A sliding window of switch-start instants, capped at `max` per [`WINDOW`].
#[derive(Debug)]
pub(crate) struct SwitchLimit {
    max: u64,
    starts: Mutex<VecDeque<Instant>>,
}

/// The seconds one refused attempt is asked to wait, from the moment the oldest place in the
/// window leaves it. A newtype because it is a duration in whole seconds with a floor, and a bare
/// `u32` at a call site says nothing about which of the two it is (rule 14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RetryAfter(u32);

impl RetryAfter {
    /// The hint for `left`: [`secs_rounded_up`], the rule this module owns. `left` is never wider
    /// than [`WINDOW`] (the caller subtracts the age of the oldest start from the window), so the
    /// hint is at most its 60 seconds.
    fn new(left: Duration) -> Self {
        Self(secs_rounded_up(left))
    }

    /// The number the `Retry-After` header carries.
    pub(crate) fn secs(self) -> u32 {
        self.0
    }
}

/// The whole seconds of a window that has `left` of it to run: **rounded up** (M-2 — a client that
/// obeys a hint of the floor is refused again for the fraction the floor dropped), and never less
/// than one, so no answer ever asks for zero. The switch window's hint, the dwell's and the
/// backoff's seconds are the same rule, and this is its one home (N-m7): `switching` counts the
/// seconds of its refusals here.
pub(crate) fn secs_rounded_up(left: Duration) -> u32 {
    let secs = left
        .as_secs()
        .saturating_add(u64::from(left.subsec_nanos() > 0))
        .max(u64::from(MIN_RETRY_SECS));
    u32::try_from(secs).unwrap_or(u32::MAX)
}

/// The place one switch attempt holds in the window, as the attempt's guard owns it.
#[derive(Debug)]
pub(crate) struct Place {
    /// The ledger to give the place back to. `None` is a kept place — the switch started, so the
    /// window holds it for the whole of [`WINDOW`] — and the window of a limit of `0`, which
    /// takes nothing and gives nothing back.
    limit: Option<Arc<SwitchLimit>>,
    /// The instant pushed into the window: the entry this guard owns, and the one it removes.
    at: Instant,
}

impl Place {
    /// The attempt started a switch: the place stays in the window for its whole width.
    pub(crate) fn keep(mut self) {
        self.limit = None;
    }

    /// The attempt ended having started nothing: the place goes back to the window, and the next
    /// attempt may take it at once. `InFlight::release_place` calls this on the answers that
    /// started no switch; dropping the guard does the same, which is why every early return of
    /// the switch flow gives the place back.
    pub(crate) fn release(self) {
        drop(self);
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(limit) = self.limit.take() {
            limit.release_at(self.at);
        }
    }
}

impl SwitchLimit {
    /// The gateway's limiter for `[settings].gateway_switch_max_per_minute = max`; `0` is no
    /// limit, and the limiter asks for nothing and refuses nothing.
    pub(crate) fn new(max: u64) -> Arc<Self> {
        Arc::new(Self {
            max,
            starts: Mutex::new(VecDeque::new()),
        })
    }

    /// The one operation of the window: prune, compare, record — **under a single lock**
    /// (R-M3-46, I-2). `Ok(place)` is a fresh attempt's place, taken at `now`; `Err(hint)` is the
    /// refusal, and it changed nothing, so a request refused here started and fenced nothing.
    /// Two leaders that ask at the same instant are answered one after the other and the second
    /// reads the first one's entry: the cap holds under concurrency.
    pub(crate) fn reserve(self: &Arc<Self>, now: Instant) -> Result<Place, RetryAfter> {
        let mut starts = self.starts.lock_recover();
        if self.max == 0 {
            return Ok(Place {
                limit: None,
                at: now,
            });
        }
        let window_start = now.checked_sub(WINDOW).unwrap_or(now);
        while starts.front().is_some_and(|first| *first <= window_start) {
            starts.pop_front();
        }
        if u64::try_from(starts.len()).unwrap_or(u64::MAX) >= self.max {
            let oldest = starts.front().copied().unwrap_or(now);
            let left = WINDOW.saturating_sub(now.saturating_duration_since(oldest));
            return Err(RetryAfter::new(left));
        }
        starts.push_back(now);
        drop(starts);
        Ok(Place {
            limit: Some(Arc::clone(self)),
            at: now,
        })
    }

    /// A place given back: the entry this attempt pushed leaves the window. One removal only, so
    /// the same instant can never free two places, and a place that already left frees nothing.
    fn release_at(&self, at: Instant) {
        let mut starts = self.starts.lock_recover();
        if let Some(index) = starts.iter().position(|start| *start == at) {
            starts.remove(index);
        }
    }
}

#[cfg(all(test, unix))]
impl super::GatewayPorts {
    /// The places the switch window holds: the attempts that started and kept their place inside
    /// the width (R-M3-46). The leaf this module owns, read by the tests of the window — the
    /// gateway-level pair in `switch_limit_tests`, which is where "many rounds, one place" and
    /// "the cap holds under concurrency" are pinned.
    pub(crate) fn switch_window_places(&self) -> usize {
        self.switch_limit.starts.lock_recover().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window's answer at `now`, as the number a refusal carries: `Some(secs)` when the
    /// attempt is refused, `None` when it is granted — and a granted place is given straight back,
    /// so this reader of the window changes nothing.
    fn refusal(limit: &Arc<SwitchLimit>, now: Instant) -> Option<u32> {
        match limit.reserve(now) {
            Ok(place) => {
                place.release();
                None
            }
            Err(hint) => Some(hint.secs()),
        }
    }

    #[test]
    fn a_full_window_refuses_with_the_seconds_the_oldest_needs_to_age_out() {
        let limit = SwitchLimit::new(2);
        let now = Instant::now();

        let first = limit.reserve(now).expect("the window is empty");
        let second = limit.reserve(now).expect("the window has one place left");
        // R-M3-46: the place is the attempt's, and both attempts started their switch.
        first.keep();
        second.keep();

        // The window is full: the answer names the seconds until the oldest start leaves it.
        assert_eq!(
            refusal(&limit, now),
            Some(60),
            "the oldest starts the whole window"
        );
        // 59 s later the oldest is one second from out, and the hint says one.
        let later = now + Duration::from_secs(59);
        assert_eq!(refusal(&limit, later), Some(1));
        assert_eq!(
            refusal(&limit, later + Duration::from_millis(500)),
            Some(1),
            "the hint never names zero, and the half second rounds up (M-2)"
        );

        // The two starts of `now` leave the window at 60 s, and the limiter admits again.
        let third = limit
            .reserve(now + Duration::from_secs(60))
            .expect("the two starts of `now` have aged out");
        third.keep();
        let fourth = limit
            .reserve(now + Duration::from_secs(60))
            .expect("the window has one place left");
        assert_eq!(
            refusal(&limit, now + Duration::from_secs(60)),
            Some(60),
            "the two places that stand are each this instant old"
        );
        fourth.release();
        assert_eq!(
            refusal(&limit, now + Duration::from_secs(60)),
            None,
            "a place given back is a place for the next attempt"
        );
    }

    /// M-2: the hint is rounded up, not down. A window with 59.4 s left is a `Retry-After` of 60:
    /// a client that obeys 59 is refused again for the fraction of a second the floor dropped.
    #[test]
    fn the_hint_rounds_up_over_a_partial_second() {
        let limit = SwitchLimit::new(1);
        let now = Instant::now();
        limit.reserve(now).expect("the window is empty").keep();

        assert_eq!(
            refusal(&limit, now + Duration::from_millis(600)),
            Some(60),
            "59.4 s of window left is 60, not 59"
        );
        assert_eq!(
            refusal(&limit, now + Duration::from_millis(1_400)),
            Some(59),
            "58.6 left is 59: the fraction is never dropped"
        );
        assert_eq!(
            refusal(&limit, now + Duration::from_secs(60)),
            None,
            "the start aged out at exactly 60 s, and the hint of the moment before said one"
        );
    }

    /// R-M3-46: the give-back. A place released leaves the window exactly as it was; a place that
    /// was kept stands to the end of its width, and one entry is never given twice.
    #[test]
    fn a_released_place_frees_the_window_and_a_kept_one_does_not() {
        let limit = SwitchLimit::new(1);
        let now = Instant::now();

        let place = limit.reserve(now).expect("an empty window");
        assert_eq!(
            refusal(&limit, now + Duration::from_millis(1)),
            Some(60),
            "the taken place fills a window of one"
        );
        place.release();
        let second = limit
            .reserve(now + Duration::from_millis(1))
            .expect("the place came back");
        assert_eq!(
            refusal(&limit, now + Duration::from_millis(2)),
            Some(60),
            "while the attempt holds its place, the window is full"
        );
        second.keep();
        assert_eq!(
            refusal(&limit, now + Duration::from_secs(30)),
            Some(31),
            "a kept place is the window's for its whole width: 30.001 s left is 31"
        );
        assert_eq!(
            limit.starts.lock_recover().len(),
            1,
            "one entry: the kept place, and no double book-keeping"
        );
    }

    /// One thread's side of the race: stand at the barrier, then ask the window for a place.
    fn reserve_at_the_barrier(
        limit: &Arc<SwitchLimit>,
        barrier: &std::sync::Barrier,
        now: Instant,
    ) -> Option<Place> {
        barrier.wait();
        limit.reserve(now).ok()
    }

    /// R-M3-46 (I-2): the check and the record are **one** operation, so concurrent leaders are
    /// answered one place at a time and the cap holds.
    #[test]
    fn concurrent_reserves_never_take_the_window_past_its_cap() {
        let limit = SwitchLimit::new(3);
        let barrier = std::sync::Barrier::new(8);
        let now = Instant::now();
        let shared = Arc::clone(&limit);
        // Each thread keeps the place it is granted: a place handed back by a guard's drop
        // would open the window again, and what this test counts is the answer of the check.
        let gate = &barrier;
        let places: Vec<_> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    let limit = Arc::clone(&shared);
                    scope.spawn(move || reserve_at_the_barrier(&limit, gate, now))
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().ok().flatten())
                .collect()
        });
        let granted: Vec<_> = places.into_iter().flatten().collect();
        assert_eq!(granted.len(), 3, "the cap is the cap under concurrency");
        assert_eq!(
            limit.starts.lock_recover().len(),
            3,
            "and the window holds exactly what it granted"
        );
        drop(granted);
        assert!(
            limit.starts.lock_recover().is_empty(),
            "the guards give their places back"
        );
    }

    #[test]
    fn the_window_of_zero_never_asks_the_limiter_anything() {
        let limit = SwitchLimit::new(0);
        let now = Instant::now();

        for _ in 0..100 {
            let place = limit.reserve(now).expect("0 is no limit");
            assert!(
                place.limit.is_none(),
                "a window of zero takes no entry to give back"
            );
            place.keep();
        }
        assert!(
            limit.starts.lock_recover().is_empty(),
            "a limit of zero keeps no window"
        );
    }
}
