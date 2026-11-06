//! The big number as a speed gauge: it eases toward the newest reading, never invents one, and
//! stops asking for redraws once it has arrived.

use super::derive;
use super::gauge::{FRAME, Gauge, GaugeKind, TAU};
use std::time::{Duration, Instant};

fn decode(tps: f64) -> Option<(GaugeKind, f64)> {
    Some((GaugeKind::Decode, tps))
}

fn after(start: Instant, ms: u64) -> Instant {
    start + Duration::from_millis(ms)
}

/// How far an easing step of `ms` milliseconds goes toward its target.
fn fraction(ms: u64) -> f64 {
    1.0 - (-(ms as f64) / 1000.0 / TAU.as_secs_f64()).exp()
}

#[test]
fn the_first_reading_is_shown_as_it_is_not_eased_up_from_zero() {
    let t0 = Instant::now();
    let mut gauge = Gauge::default();
    assert_eq!(gauge.shown(), None);
    assert!(gauge.aim(decode(291.4), t0));
    assert_eq!(gauge.shown(), Some(291.4));
    assert_eq!(gauge.wait(t0), None, "nothing to ease");
}

#[test]
fn a_new_reading_of_the_same_kind_is_approached_not_jumped_to() {
    let t0 = Instant::now();
    let mut gauge = Gauge::default();
    gauge.aim(decode(300.0), t0);
    // Aiming alone moves nothing on screen.
    assert!(!gauge.aim(decode(200.0), after(t0, 10)));
    assert_eq!(gauge.shown(), Some(300.0));
    assert!(gauge.wait(after(t0, 10)).is_some());

    // One frame later it is part of the way there.
    let frame = crate::clock::saturating_ms(FRAME.as_millis());
    assert!(gauge.step(after(t0, 10 + frame)));
    let expected = 300.0 - 100.0 * fraction(frame);
    let shown = gauge.shown().unwrap();
    assert!((shown - expected).abs() < 1e-9, "{shown} vs {expected}");
    assert!(shown < 300.0 && shown > 200.0);
}

#[test]
fn it_never_steps_faster_than_a_frame() {
    let t0 = Instant::now();
    let mut gauge = Gauge::default();
    gauge.aim(decode(300.0), t0);
    gauge.aim(decode(200.0), t0);
    let early = crate::clock::saturating_ms(FRAME.as_millis()) / 2;
    assert!(!gauge.step(after(t0, early)));
    assert_eq!(gauge.shown(), Some(300.0));
    // Until then it says how long to wait.
    let wait = gauge.wait(after(t0, early)).unwrap();
    assert_eq!(wait, FRAME.saturating_sub(Duration::from_millis(early)));
}

#[test]
fn it_converges_on_the_reading_stops_there_and_asks_for_nothing_more() {
    let t0 = Instant::now();
    let mut gauge = Gauge::default();
    gauge.aim(decode(300.0), t0);
    gauge.aim(decode(200.0), t0);
    let frame = crate::clock::saturating_ms(FRAME.as_millis());
    let mut previous = 300.0;
    let mut now_ms = 0;
    let mut redraws = 0;
    while gauge.wait(after(t0, now_ms)).is_some() {
        now_ms += frame;
        assert!(now_ms < 5_000, "it must settle");
        if gauge.step(after(t0, now_ms)) {
            redraws += 1;
        }
        // Monotone toward the reading, never past it.
        let shown = gauge.shown().unwrap();
        assert!(
            shown <= previous && shown >= 200.0,
            "{shown} after {previous}"
        );
        previous = shown;
    }
    assert_eq!(gauge.shown(), Some(200.0), "settled on the reading itself");
    assert!(redraws > 5 && redraws < 40, "{redraws} redraws");
    // Settled: no more steps, no more redraws.
    assert!(!gauge.step(after(t0, now_ms + 1_000)));
    assert_eq!(gauge.wait(after(t0, now_ms + 1_000)), None);
}

#[test]
fn a_step_asks_for_a_redraw_only_when_the_digits_change() {
    let t0 = Instant::now();
    let mut gauge = Gauge::default();
    gauge.aim(decode(300.0), t0);
    // Another reading that rounds to the same digits has nothing to ease.
    assert!(!gauge.aim(decode(300.4), after(t0, 5)));
    assert_eq!(gauge.shown(), Some(300.4));
    assert_eq!(gauge.wait(after(t0, 5)), None);

    // A far reading: every frame that redraws shows different digits than the last redraw.
    gauge.aim(decode(100.0), after(t0, 10));
    let mut drawn = derive::rate(gauge.shown().unwrap());
    let frame = crate::clock::saturating_ms(FRAME.as_millis());
    for n in 1..60 {
        let changed = gauge.step(after(t0, 10 + n * frame));
        let now_drawn = derive::rate(gauge.shown().unwrap());
        assert_eq!(
            changed,
            now_drawn != drawn,
            "step {n}: {drawn} -> {now_drawn}"
        );
        drawn = now_drawn;
    }
    assert_eq!(drawn, "100");
}

#[test]
fn a_change_of_what_the_number_says_snaps() {
    let t0 = Instant::now();
    let mut gauge = Gauge::default();
    gauge.aim(Some((GaugeKind::Prompt, 8_000.0)), t0);
    // Prefill gives way to decode: the prompt speed is not eased down to the decode speed.
    assert!(gauge.aim(decode(290.0), after(t0, 100)));
    assert_eq!(gauge.shown(), Some(290.0));
    assert_eq!(gauge.wait(after(t0, 100)), None);
}

#[test]
fn a_reading_that_comes_from_or_goes_to_nothing_snaps() {
    let t0 = Instant::now();
    let mut gauge = Gauge::default();
    gauge.aim(decode(290.0), t0);
    assert!(gauge.aim(None, after(t0, 100)));
    assert_eq!(gauge.shown(), None);
    // Nothing to ease from: the next reading is shown as it is, not from the old one.
    assert!(gauge.aim(decode(120.0), after(t0, 200)));
    assert_eq!(gauge.shown(), Some(120.0));
    assert_eq!(gauge.wait(after(t0, 200)), None);
    assert!(gauge.aim(None, after(t0, 300)));
    // And a gauge with nothing to show stays quiet.
    assert!(!gauge.aim(None, after(t0, 400)));
    assert!(!gauge.step(after(t0, 500)));
    assert_eq!(gauge.wait(after(t0, 500)), None);
}

#[test]
fn an_average_is_not_a_moving_quantity_and_is_never_eased() {
    let t0 = Instant::now();
    let mut gauge = Gauge::default();
    gauge.aim(Some((GaugeKind::Average, 280.0)), t0);
    assert!(gauge.aim(Some((GaugeKind::Average, 250.0)), after(t0, 100)));
    assert_eq!(gauge.shown(), Some(250.0));
    assert_eq!(gauge.wait(after(t0, 100)), None);
}

#[test]
fn easing_is_continuous_when_the_reading_changes_again_on_the_way() {
    let t0 = Instant::now();
    let mut gauge = Gauge::default();
    gauge.aim(decode(300.0), t0);
    gauge.aim(decode(200.0), t0);
    let frame = crate::clock::saturating_ms(FRAME.as_millis());
    gauge.step(after(t0, frame));
    let midway = gauge.shown().unwrap();
    // A newer reading, above where the number is now, turns it around from where it is: it
    // starts from neither the old target nor the new one.
    assert!(!gauge.aim(decode(290.0), after(t0, frame + 5)));
    assert_eq!(gauge.shown(), Some(midway));
    gauge.step(after(t0, 2 * frame + 5));
    let next = gauge.shown().unwrap();
    assert!(
        next > midway && next < 290.0,
        "{midway} -> {next}, toward 290"
    );
}

#[test]
fn a_long_gap_does_not_overshoot() {
    let t0 = Instant::now();
    let mut gauge = Gauge::default();
    gauge.aim(decode(300.0), t0);
    gauge.aim(decode(100.0), t0);
    // The loop was blocked for ten seconds: the gauge lands on the reading, not beyond it.
    assert!(gauge.step(after(t0, 10_000)));
    assert_eq!(gauge.shown(), Some(100.0));
    assert_eq!(gauge.wait(after(t0, 10_000)), None);
}

#[test]
fn the_screen_follows_the_gauge_only_while_the_gauge_follows_the_snapshot() {
    let t0 = Instant::now();
    let mut gauge = Gauge::default();
    gauge.aim(decode(300.0), t0);
    gauge.aim(decode(200.0), t0);
    gauge.step(after(t0, 70));
    let eased = gauge.shown().unwrap();
    // The reading the gauge is aimed at: the eased value.
    assert_eq!(gauge.display(decode(200.0)), Some(eased));
    // A number the gauge was not told about is drawn as it is.
    assert_eq!(gauge.display(decode(150.0)), Some(150.0));
    assert_eq!(gauge.display(Some((GaugeKind::Prompt, 200.0))), Some(200.0));
    assert_eq!(gauge.display(None), None);
}
