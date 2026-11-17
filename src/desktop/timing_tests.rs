//! The timing store: the percentiles, the bound of a name's samples, the words of a line, the one
//! read of the variable, and what a closure's type name says about the command it belongs to.

use super::timing::{
    ByteStats, KEPT, Kind, StartTimes, TIMING_ENV, Timing, function_of, install, time,
};
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

fn micros(count: u64) -> Duration {
    Duration::from_micros(count)
}

fn millis(count: u64) -> Duration {
    Duration::from_millis(count)
}

#[test]
fn the_percentiles_of_a_known_series_are_the_nearest_ranks() {
    let timing = Timing::on();
    // 100 samples, 1 ms to 100 ms, in a scrambled order: the order of arrival is not the rank
    for step in 0..100_u64 {
        timing.record(Kind::Command, "dashboard", millis((step * 37) % 100 + 1));
    }
    let stats = timing.stats(Kind::Command, "dashboard").expect("samples");
    assert_eq!(stats.count, 100);
    assert_eq!(stats.p50, millis(50));
    assert_eq!(stats.p95, millis(95));
    assert_eq!(stats.max, millis(100));
    assert_eq!(stats.bytes, None);
}

#[test]
fn one_sample_is_every_percentile_and_a_name_with_none_has_no_figures() {
    let timing = Timing::on();
    timing.record(Kind::Poller, "turn", micros(250));
    let stats = timing.stats(Kind::Poller, "turn").expect("one sample");
    assert_eq!(
        (stats.p50, stats.p95, stats.max),
        (micros(250), micros(250), micros(250))
    );
    assert!(timing.stats(Kind::Poller, "poll").is_none());
    // the same word under another kind is another name
    assert!(timing.stats(Kind::Command, "turn").is_none());
}

#[test]
fn a_name_keeps_its_last_samples_and_counts_and_maxes_over_all_of_them() {
    let timing = Timing::on();
    let total = u64::try_from(KEPT).expect("a small bound") + 500;
    for sample in 1..=total {
        timing.record(Kind::Event, "ib://dashboard", micros(sample));
    }
    let stats = timing
        .stats(Kind::Event, "ib://dashboard")
        .expect("samples");
    assert_eq!(stats.count, total, "the count is of every sample");
    assert_eq!(stats.max, micros(total));
    // the ring holds 501..=1524: rank 512 of 1024 is 1012, rank 973 is 1473
    assert_eq!(
        stats.p50,
        micros(1012),
        "the first 500 samples were dropped"
    );
    assert_eq!(stats.p95, micros(1473));
    // the longest of all stays even when it has left the ring
    timing.record(Kind::Event, "ib://dashboard", micros(10_000_000));
    for _ in 0..KEPT {
        timing.record(Kind::Event, "ib://dashboard", micros(1));
    }
    let stats = timing
        .stats(Kind::Event, "ib://dashboard")
        .expect("samples");
    assert_eq!(stats.max, micros(10_000_000));
    assert_eq!(stats.p95, micros(1));
}

#[test]
fn probes_that_are_off_record_nothing_and_say_nothing() {
    let timing = Timing::off();
    assert!(!timing.is_on());
    timing.record(Kind::Command, "dashboard", millis(5));
    timing.record_bytes(Kind::Event, "ib://dashboard", 26_000);
    timing.mark("toolkit");
    timing.mark("ready");
    assert!(timing.stats(Kind::Command, "dashboard").is_none());
    assert!(timing.lines("exit").is_empty());
    timing.set_start(StartTimes::default());
    assert!(timing.startup_line(None).is_none());
}

#[test]
fn only_a_one_switches_the_probes_on() {
    let on = [Some("1"), Some(" 1 "), Some("1\n")];
    let off = [
        None,
        Some(""),
        Some("0"),
        Some("true"),
        Some("yes"),
        Some("on"),
        Some("11"),
    ];
    for value in on {
        assert!(
            Timing::from_setting(value).is_on(),
            "{value:?} switches them on"
        );
    }
    for value in off {
        assert!(
            !Timing::from_setting(value).is_on(),
            "{value:?} leaves them off"
        );
    }
    assert_eq!(TIMING_ENV, "INFERENCE_BRAIN_TIMING");
}

#[test]
fn the_variable_is_read_once_and_the_first_probes_stay() {
    let first = install(Timing::on());
    let again = install(Timing::off());
    assert!(
        std::ptr::eq(first, again),
        "a second install answers the first"
    );
    assert!(again.is_on());
    // the code that is timed asks the installed probes, and never the environment
    assert_eq!(time(Kind::Window, "a_call", || 7), 7);
    assert!(
        again.stats(Kind::Window, "a_call").is_some(),
        "a call run through `time` leaves a sample"
    );
}

#[test]
fn a_line_is_key_value_words_a_script_can_split() {
    let timing = Timing::on();
    timing.record(
        Kind::Command,
        "telemetry_history",
        Duration::from_nanos(1_234_567),
    );
    timing.record(
        Kind::Command,
        "telemetry_history",
        Duration::from_nanos(2_000_000),
    );
    for bytes in [100, 300, 200] {
        timing.record(Kind::Event, "ib://dashboard", micros(1500));
        timing.record_bytes(Kind::Event, "ib://dashboard", bytes);
    }
    let lines = timing.lines("exit");
    assert_eq!(
        lines,
        [
            "timing at=exit kind=command name=telemetry_history count=2 p50_ms=1.234 p95_ms=2.000 max_ms=2.000",
            "timing at=exit kind=event name=ib://dashboard count=3 p50_ms=1.500 p95_ms=1.500 max_ms=1.500 bytes_p50=200 bytes_p95=300 bytes_max=300",
        ]
    );
    for line in &lines {
        assert!(!line.contains('\n'), "one name is one line: {line}");
        let words: Vec<&str> = line.split(' ').collect();
        assert_eq!(words[0], "timing");
        assert!(words[1..].iter().all(|word| word.contains('=')), "{line}");
    }
    let stats = timing
        .stats(Kind::Event, "ib://dashboard")
        .expect("samples");
    assert_eq!(
        stats.bytes,
        Some(ByteStats {
            p50: 200,
            p95: 300,
            max: 300
        })
    );
}

#[test]
fn the_start_up_line_comes_once_after_the_page_reports_and_names_every_step() {
    let timing = Timing::on();
    let times = StartTimes {
        prepare: millis(12),
        service_open: micros(10_500),
        daemon: millis(80),
        attach: micros(21_250),
        look: micros(5),
    };
    timing.set_start(times);
    timing.mark("toolkit");
    assert!(
        timing.startup_line(None).is_none(),
        "the line waits for the page's report"
    );
    timing.mark("core");
    timing.mark("ready");
    timing.mark("ready");
    let line = timing
        .startup_line(Some(millis(140)))
        .expect("the page has reported");
    assert!(line.starts_with(
        "timing at=startup prepare_ms=12.000 service_open_ms=10.500 daemon_ms=80.000 attach_ms=21.250 look_ms=0.005 toolkit_at_ms="
    ), "{line}");
    let at: Vec<&str> = line
        .split(' ')
        .filter_map(|word| word.split_once("_at_ms=").map(|(name, _)| name))
        .collect();
    assert_eq!(
        at,
        ["toolkit", "core", "ready"],
        "the marks, once each, in order: {line}"
    );
    assert!(line.ends_with("page_paint_ms=140.000"), "{line}");
    assert!(timing.startup_line(None).is_none(), "said once");
}

#[test]
fn a_command_is_named_by_the_function_its_closure_was_written_in() {
    let rows = [
        (
            "shell::commands::core::app_info::{{closure}}::{{closure}}",
            "app_info",
        ),
        (
            "shell::commands::core::energy_history::{{closure}}::{{closure}}",
            "energy_history",
        ),
        ("shell::commands::core::dashboard::{{closure}}", "dashboard"),
        ("a::b::plain", "plain"),
        ("lonely", "lonely"),
        ("lonely::{{closure}}", "lonely"),
    ];
    for (type_name, name) in rows {
        assert_eq!(function_of(type_name), name, "{type_name}");
    }
}

fn name_of<F>(_closure: &F) -> &'static str {
    function_of(std::any::type_name::<F>())
}

/// The shape of a wrapper of `commands/core.rs`: an `async fn` that hands a closure to a generic
/// function. What this toolchain calls that closure is what the real table is named by.
async fn a_wrapper() -> &'static str {
    let call = |shell: u8| shell;
    name_of(&call)
}

#[test]
fn the_toolchains_name_for_a_closure_in_an_async_fn_is_the_function() {
    let mut wrapper = pin!(a_wrapper());
    let mut context = Context::from_waker(Waker::noop());
    let Poll::Ready(name) = wrapper.as_mut().poll(&mut context) else {
        panic!("a wrapper with nothing to wait for answers at its first poll");
    };
    assert_eq!(name, "a_wrapper");
    let local = || ();
    assert_eq!(
        name_of(&local),
        "the_toolchains_name_for_a_closure_in_an_async_fn_is_the_function"
    );
}
