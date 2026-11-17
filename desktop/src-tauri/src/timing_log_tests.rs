//! The shell's half of the timing probes: an event leaves its time and its size under its channel,
//! a page's paint is counted from its build, and a report files the paint.

use std::time::{Duration, Instant};

use inference_brain::desktop::timing::{Kind, Timing, install};
use inference_brain::desktop::{ConnectionState, DesktopEvent};

use crate::door_fixture_tests::{Asked, DoorLog, waits_for};
use crate::shell::forward;
use crate::timing_log::{event_held_back, page_painted};
use crate::window::Watchdog;

#[test]
fn a_forwarded_event_leaves_its_time_and_the_size_of_its_payload_under_its_channel() {
    let probes = install(Timing::on());
    let (door, seen) = DoorLog::new("main");

    forward(
        door.as_ref(),
        &DesktopEvent::Connection(ConnectionState::Lost),
    );

    assert!(waits_for(&seen, |asked| matches!(
        asked,
        Asked::Emitted { channel, .. } if channel == "ib://connection"
    )));
    let sent = probes
        .stats(Kind::Event, "ib://connection")
        .expect("the event was timed");
    assert!(sent.count >= 1);
    // the payload is the JSON word `"lost"`, six bytes
    assert_eq!(sent.bytes.map(|bytes| bytes.max), Some(6));
    let made = probes
        .stats(Kind::Payload, "ib://connection")
        .expect("the making of the payload was timed apart");
    assert!(
        made.max <= sent.max,
        "the payload is part of the event: {made:?} {sent:?}"
    );
}

#[test]
fn a_dashboard_that_was_held_back_is_counted_under_its_own_name_and_no_other_event_is() {
    let probes = install(Timing::on());
    let before = probes
        .stats(Kind::Event, "ib://dashboard-held-back")
        .map_or(0, |held| held.count);

    event_held_back("ib://dashboard");
    event_held_back("ib://dashboard");
    event_held_back("ib://connection");

    let held = probes
        .stats(Kind::Event, "ib://dashboard-held-back")
        .expect("the held-back dashboards were counted");
    // other tests of the shell hold dashboards back too, and the probes are the process's
    assert!(held.count >= before + 2, "two dashboards were counted");
    assert!(
        probes
            .stats(Kind::Event, "ib://connection-held-back")
            .is_none(),
        "an event that is not a dashboard has no such name"
    );
    assert_eq!(
        held.max,
        Duration::ZERO,
        "a poll that was not sent took no time"
    );
}

#[test]
fn a_page_is_painted_that_long_after_its_build_and_a_window_not_shown_has_no_paint() {
    let watchdog = Watchdog::new();
    let built = Instant::now();
    assert_eq!(
        watchdog.since_built(built),
        None,
        "no window has been shown"
    );

    watchdog.start(built);
    assert_eq!(
        watchdog.since_built(built + Duration::from_millis(250)),
        Some(Duration::from_millis(250))
    );
    let rebuilt = built + Duration::from_secs(10);
    watchdog.restart(rebuilt);
    assert_eq!(
        watchdog.since_built(rebuilt + Duration::from_millis(40)),
        Some(Duration::from_millis(40)),
        "a window built again is counted from its own build"
    );
}

#[test]
fn a_page_that_reports_files_its_paint() {
    let probes = install(Timing::on());

    page_painted(Some(Duration::from_millis(140)));

    let paint = probes
        .stats(Kind::Window, "page_paint")
        .expect("the paint was filed");
    assert!(paint.max >= Duration::from_millis(140));
}
