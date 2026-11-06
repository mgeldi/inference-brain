//! The counters' own logic, with no process, socket or file in it (T-094): what a model's counts
//! do with a start, a finish and a drop; the windows of the last hour, kept as whole minutes of
//! the counters' monotonic clock; and the reading of a `usage` object out of the end of an
//! answer. The subject is a data structure, so these tests build on every target (see
//! `development.md`, "Unix gating"); the requests that run end to end over a real listener are in
//! `counters_tests`, which stays gated to Unix.

use super::counters::{RequestCounters, Usage, UsageTail};
use crate::protocol::request_telemetry::GatewayRequestsDto;
use std::sync::Arc;

const MIN: u64 = 60_000;

fn counts(counters: &Arc<RequestCounters>, model: &str, now_ms: u64) -> GatewayRequestsDto {
    counters.snapshot(model, now_ms)
}

#[test]
fn a_request_is_started_then_finished_or_failed_and_in_flight_is_the_difference() {
    let counters = RequestCounters::new();
    let first = counters.begin_at("alpha", 1_000);
    let second = counters.begin_at("alpha", 1_001);
    let third = counters.begin_at("alpha", 1_002);
    let seen = counts(&counters, "alpha", 2_000);
    assert_eq!((seen.started, seen.in_flight), (3, 3));

    first.finish();
    drop(second);
    let seen = counts(&counters, "alpha", 2_000);
    assert_eq!(
        (seen.started, seen.finished, seen.failed, seen.in_flight),
        (3, 1, 1, 1),
        "a meter dropped without finishing is a failed request"
    );
    third.finish();
    assert_eq!(counts(&counters, "alpha", 2_000).in_flight, 0);
}

#[test]
fn the_models_are_counted_apart_and_an_unknown_one_is_all_zeros() {
    let counters = RequestCounters::new();
    counters.begin_at("alpha", 1_000).finish();
    let _held = counters.begin_at("beta", 1_000);
    assert_eq!(counts(&counters, "alpha", 2_000).finished, 1);
    assert_eq!(counts(&counters, "alpha", 2_000).in_flight, 0);
    assert_eq!(counts(&counters, "beta", 2_000).in_flight, 1);
    assert_eq!(
        counts(&counters, "gamma", 2_000),
        GatewayRequestsDto::default()
    );
}

#[test]
fn an_answer_that_is_a_server_error_is_a_failed_request() {
    let counters = RequestCounters::new();
    let mut ok = counters.begin_at("alpha", 1_000);
    ok.answered(404);
    ok.finish();
    let mut broken = counters.begin_at("alpha", 1_000);
    broken.answered(503);
    broken.set_usage(Usage {
        prompt_tokens: 9,
        completion_tokens: 9,
    });
    broken.finish();
    let seen = counts(&counters, "alpha", 2_000);
    assert_eq!((seen.finished, seen.failed), (1, 1));
    assert_eq!(
        (seen.usage_answers, seen.prompt_tokens),
        (0, 0),
        "a failed answer adds no tokens"
    );
}

#[test]
fn tokens_are_summed_over_the_answers_that_carried_a_usage_object() {
    let counters = RequestCounters::new();
    for (prompt, completion) in [(10, 5), (7, 3)] {
        let mut meter = counters.begin_at("alpha", 1_000);
        meter.set_usage(Usage {
            prompt_tokens: prompt,
            completion_tokens: completion,
        });
        meter.finish();
    }
    counters.begin_at("alpha", 1_000).finish();
    let seen = counts(&counters, "alpha", 2_000);
    assert_eq!(seen.finished, 3);
    assert_eq!(
        (
            seen.usage_answers,
            seen.prompt_tokens,
            seen.completion_tokens
        ),
        (2, 17, 8)
    );
}

/// The three windows of one read: the starts of the last minute, ten minutes and hour.
fn windows(counters: &Arc<RequestCounters>, at_ms: u64) -> (u64, u64, u64) {
    let seen = counts(counters, "alpha", at_ms);
    (seen.started_1m, seen.started_10m, seen.started_1h)
}

#[test]
fn the_windows_count_the_starts_inside_them() {
    let counters = RequestCounters::new();
    let now = 100 * MIN;
    // The ages of the four starts are the task's own: half a minute, five, thirty and
    // sixty-one minutes. They are fed oldest first, the order a monotonic clock gives them.
    for age in [61 * MIN, 30 * MIN, 5 * MIN, 30_000] {
        counters.begin_at("alpha", now - age).finish();
    }
    let seen = counts(&counters, "alpha", now);
    assert_eq!(
        (
            seen.started,
            seen.started_1m,
            seen.started_10m,
            seen.started_1h
        ),
        (4, 1, 2, 3),
        "the total keeps counting past the hour; the windows do not"
    );
    assert_eq!(
        windows(&counters, now + 45 * MIN),
        (0, 0, 2),
        "the windows move with the clock, the totals do not"
    );
}

/// N-2: a window of N minutes is the current minute and the N whole minutes before it, so a start
/// younger than N minutes is never missed, whichever second of its minute the read falls in; a
/// start that is N+1 minutes old or more is never counted. The window spans N to N+1 minutes.
#[test]
fn a_window_never_misses_a_start_younger_than_it_and_reaches_one_minute_further_at_most() {
    for (minutes, window) in [(1, 0), (10, 1), (60, 2)] {
        for into_minute in [0, 1, 30_000, 59_999] {
            let read = 200 * MIN + into_minute;
            let young = RequestCounters::new();
            young.begin_at("alpha", read - (minutes * MIN - 1)).finish();
            let old = RequestCounters::new();
            old.begin_at("alpha", read - (minutes + 1) * MIN).finish();
            let pick = |(one, ten, hour): (u64, u64, u64)| [one, ten, hour][window];
            assert_eq!(
                pick(windows(&young, read)),
                1,
                "a start just under {minutes} min old is in its window, read at +{into_minute} ms"
            );
            assert_eq!(
                pick(windows(&old, read)),
                0,
                "a start {} min old is out of the {minutes} min window, read at +{into_minute} ms",
                minutes + 1
            );
        }
    }
}

#[test]
fn a_start_one_second_before_the_read_is_in_the_last_minute_across_a_minute_edge() {
    let counters = RequestCounters::new();
    counters.begin_at("alpha", 59 * MIN + 59_000).finish();
    assert_eq!(
        windows(&counters, 60 * MIN),
        (1, 1, 1),
        "the start stands in the minute before the read's: still inside the 1 min window"
    );
}

#[test]
fn the_hour_is_the_current_minute_and_the_60_before_it() {
    let counters = RequestCounters::new();
    for at in [39 * MIN, 40 * MIN, 99 * MIN] {
        counters.begin_at("alpha", at).finish();
    }
    let seen = counts(&counters, "alpha", 100 * MIN);
    assert_eq!(
        (seen.started, seen.started_1m, seen.started_1h),
        (3, 1, 2),
        "a start of 60 minutes ago is in the hour and one of 61 is not"
    );
}

/// N-1: after an idle gap the first start is in every window that reaches it. A gap of the whole
/// bucket count (61 minutes) or more clears the buckets and starts them again at the new minute;
/// a smaller gap opens exactly `gap` empty buckets, so the hour still holds the start before it
/// up to a gap of 60 minutes and not beyond.
#[test]
fn a_start_after_an_idle_gap_is_in_every_window_that_reaches_it() {
    // (gap in minutes, the windows at the second start, the buckets held after it)
    let cases = [
        (1, (2, 2, 2), 2),
        (2, (1, 2, 2), 3),
        (10, (1, 2, 2), 11),
        (11, (1, 1, 2), 12),
        (59, (1, 1, 2), 60),
        (60, (1, 1, 2), 61),
        (61, (1, 1, 1), 1),
        (62, (1, 1, 1), 1),
        (100, (1, 1, 1), 1),
        (200, (1, 1, 1), 1),
        (600, (1, 1, 1), 1),
    ];
    for (gap, expected, held) in cases {
        let counters = RequestCounters::new();
        counters.begin_at("alpha", 5 * MIN).finish();
        counters.begin_at("alpha", (5 + gap) * MIN + 1_000).finish();
        assert_eq!(
            windows(&counters, (5 + gap) * MIN + 2_000),
            expected,
            "the windows right after a start that follows a gap of {gap} min"
        );
        assert_eq!(
            counters.minutes_held("alpha"),
            held,
            "the buckets held after a gap of {gap} min: a gap of 61 or more starts them again"
        );
        assert_eq!(counts(&counters, "alpha", (5 + gap) * MIN).started, 2);
    }
}

/// N-1: a read long after the last start finds nothing in any window, and the starts that follow
/// an idle night count at once and are not eaten by the buckets that were there.
#[test]
fn a_read_long_after_the_last_start_is_empty_and_the_next_start_counts_at_once() {
    let counters = RequestCounters::new();
    for minute in [0, 1, 2] {
        counters.begin_at("alpha", minute * MIN).finish();
    }
    assert_eq!(
        windows(&counters, 2 * MIN),
        (2, 3, 3),
        "the 1 min window is the current minute and the one before it"
    );
    assert_eq!(
        windows(&counters, 300 * MIN),
        (0, 0, 0),
        "a read hours after the last start has nothing in its windows"
    );
    for (index, minute) in [300, 300, 301].into_iter().enumerate() {
        counters.begin_at("alpha", minute * MIN).finish();
        let seen = windows(&counters, minute * MIN);
        let expected = u64::try_from(index).unwrap() + 1;
        assert_eq!(
            seen,
            (expected, expected, expected),
            "start {} after the idle night is in every window the moment it is counted",
            index + 1
        );
    }
    assert_eq!(counters.minutes_held("alpha"), 2);
}

/// N-1 and the bucket bound: the buckets never outgrow the hour however the starts are spread, the
/// front bucket is always the minute the label says, and every window reads what a count of the
/// stamps would.
#[test]
fn the_windows_agree_with_a_plain_count_of_the_stamps_over_every_gap() {
    let gaps = [
        0, 0, 1, 1, 5, 59, 60, 61, 62, 0, 1, 200, 3, 10, 600, 1, 61, 60, 1, 2, 120,
    ];
    let counters = RequestCounters::new();
    let mut stamps: Vec<u64> = Vec::new();
    let mut clock = 7 * MIN;
    for (index, gap) in gaps.into_iter().enumerate() {
        clock += gap * MIN + u64::try_from(index % 3).unwrap() * 17_000;
        counters.begin_at("alpha", clock).finish();
        stamps.push(clock);
        for ahead in [0, 1, 9, 10, 11, 59, 60, 61, 120] {
            let read = clock + ahead * MIN;
            let in_window = |minutes: u64| {
                stamps
                    .iter()
                    .filter(|stamp| **stamp / MIN + minutes >= read / MIN)
                    .map(|_| 1_u64)
                    .sum::<u64>()
            };
            assert_eq!(
                windows(&counters, read),
                (in_window(1), in_window(10), in_window(60)),
                "start {index} (gap {gap} min), read {ahead} min after it"
            );
        }
        assert!(
            counters.minutes_held("alpha") <= RequestCounters::MINUTES_KEPT,
            "the buckets never outgrow the hour"
        );
    }
}

/// A start stamped a moment before the newest one (two connections that took their stamp before
/// the lock) is counted in the newest minute; the windows stay in order.
#[test]
fn a_start_stamped_before_the_newest_is_counted_in_the_newest_minute() {
    let counters = RequestCounters::new();
    counters.begin_at("alpha", 10 * MIN + 1).finish();
    counters.begin_at("alpha", 10 * MIN - 1).finish();
    assert_eq!(windows(&counters, 10 * MIN + 2), (2, 2, 2));
    assert_eq!(counters.minutes_held("alpha"), 1);
}

#[test]
fn the_hour_window_counts_every_start_of_a_burst_and_is_not_capped() {
    let counters = RequestCounters::new();
    let burst = 4_200;
    for _ in 0..burst {
        counters.begin_at("alpha", 1_000).finish();
    }
    let seen = counts(&counters, "alpha", 2_000);
    assert_eq!(seen.started, burst);
    assert_eq!(
        (seen.started_1m, seen.started_10m, seen.started_1h),
        (burst, burst, burst),
        "a busy minute reads as itself, not as the cap of the list that remembered it"
    );
}

#[test]
fn a_start_that_lies_after_the_read_is_in_no_window_of_that_read() {
    let counters = RequestCounters::new();
    counters.begin_at("alpha", 100 * MIN).finish();
    // A read of a clock that stepped back 30 s: the start is in its own minute, and a window
    // that ends before that minute holds none of it.
    let seen = counts(&counters, "alpha", 99 * MIN);
    assert_eq!(
        (seen.started_1m, seen.started_10m, seen.started_1h),
        (0, 0, 0),
        "the windows never move a start that lies after the read"
    );
}

/// The counters read a clock of their own, monotonic from the gateway's start: a start is stamped
/// on it, a read is of it, and the wall clock (NTP, a manual set) cannot move a count between
/// the two (M3).
#[test]
fn the_windows_run_on_their_own_monotonic_clock() {
    let counters = RequestCounters::new();
    let meter = counters.begin("alpha");
    let at = counters.now_ms();
    assert!(
        at < MIN,
        "the counters' clock counts the milliseconds the gateway has run, not the wall clock: {at}"
    );
    let seen = counts(&counters, "alpha", at);
    assert_eq!(
        (seen.started_1m, seen.in_flight),
        (1, 1),
        "a start is in the window of the clock that stamped it"
    );
    meter.finish();
    assert!(
        counters.now_ms() >= at,
        "the clock the windows run on never runs back"
    );
}

fn usage_of(body: &str) -> Option<Usage> {
    let mut tail = UsageTail::new();
    tail.push(body.as_bytes());
    tail.usage()
}

#[test]
fn a_non_stream_answer_gives_its_usage_whatever_follows_it() {
    let llama = r#"{"choices":[{"message":{"content":"hi"}}],"usage":{"completion_tokens":5,"prompt_tokens":11,"total_tokens":16},"id":"c1","timings":{"prompt_n":11}}"#;
    let openai = r#"{ "id": "c1", "usage" : { "prompt_tokens": 3, "completion_tokens": 4, "total_tokens": 7, "prompt_tokens_details": {"cached_tokens": 1} } }"#;
    for body in [llama, openai] {
        assert!(usage_of(body).is_some(), "{body}");
    }
    assert_eq!(
        usage_of(llama),
        Some(Usage {
            prompt_tokens: 11,
            completion_tokens: 5
        })
    );
    assert_eq!(
        usage_of(openai),
        Some(Usage {
            prompt_tokens: 3,
            completion_tokens: 4
        })
    );
}

#[test]
fn a_stream_gives_the_usage_of_its_last_chunk_not_the_nulls_before_it() {
    let stream = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}],\"usage\":null}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"b\"}}],\"usage\":null}\n\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":21,\"completion_tokens\":2,\"total_tokens\":23}}\n\n",
        "data: [DONE]\n\n"
    );
    assert_eq!(
        usage_of(stream),
        Some(Usage {
            prompt_tokens: 21,
            completion_tokens: 2
        })
    );
    let without = "data: {\"choices\":[{\"delta\":{}}],\"usage\":null}\n\ndata: [DONE]\n\n";
    assert_eq!(usage_of(without), None, "a null is no usage");
}

#[test]
fn the_word_usage_in_the_text_of_an_answer_is_not_a_usage_object() {
    let body = r#"{"choices":[{"message":{"content":"the \"usage\": {\"prompt_tokens\": 999} is quoted"}}]}"#;
    assert_eq!(usage_of(body), None);
}

#[test]
fn an_answer_split_into_frames_reads_as_one_and_only_its_end_is_kept() {
    let body = r#"{"usage":{"prompt_tokens":8,"completion_tokens":2}}"#;
    let mut tail = UsageTail::new();
    for piece in body.as_bytes().chunks(5) {
        tail.push(piece);
    }
    assert_eq!(
        tail.usage(),
        Some(Usage {
            prompt_tokens: 8,
            completion_tokens: 2
        })
    );

    // A long answer: the usage is at the end, the bytes before it are not kept. The tail holds
    // at most twice `KEPT_BYTES` between trims, and reads only the last `KEPT_BYTES` (M5).
    let mut long = UsageTail::new();
    for _ in 0..200 {
        long.push(&[b'x'; 1_000]);
    }
    long.push(body.as_bytes());
    assert!(long.kept() <= UsageTail::KEPT_BYTES * 2, "{}", long.kept());
    assert_eq!(long.usage().map(|usage| usage.prompt_tokens), Some(8));

    // An object whose end is outside the kept bytes is not read from a fragment.
    let mut early = UsageTail::new();
    early.push(body.as_bytes());
    for _ in 0..20 {
        early.push(&[b'x'; 1_000]);
    }
    assert_eq!(early.usage(), None);
}

#[test]
fn a_usage_object_without_the_token_counts_reads_as_none() {
    assert_eq!(usage_of(r#"{"usage":{"total_tokens":7}}"#), None);
    assert_eq!(usage_of(r#"{"usage":{"prompt_tokens":"many"}}"#), None);
    assert_eq!(
        usage_of(r#"{"usage":{"prompt_tokens":6,"total_tokens":6}}"#),
        Some(Usage {
            prompt_tokens: 6,
            completion_tokens: 0
        }),
        "an embedding reports prompt tokens only"
    );
}
