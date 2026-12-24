//! The window's life: what a close request does, how a quit runs and reports, which exit requests
//! wait for it, and the first-paint watchdog. Every fact is recorded through a channel
//! (`door_fixture_tests.rs`), so every read has its own deadline and a broken test fails in seconds instead of
//! hanging.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, OnceLock};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use inference_brain::desktop::StopKind;

use crate::commands::ShellError;
use crate::door_fixture_tests::{Asked, DoorLog, PATIENCE, TICK, not_waits_for, waits_for};
use crate::window::{
    Door, ExitAction, ExitCause, Stopper, Watchdog, WindowFact, close_requested, exit_requested,
    quit, watch_for_blank_window, window_event,
};

/// The bound of the first-paint watchdog, as the shell documents it.
const BLANK: Duration = Duration::from_secs(8);

/// The daemon stop the window asks for. `stop` says which thread ran it — the whole point of one
/// test — and waits for the test to say the daemon is gone.
struct StopperLog {
    ran_on: std::sync::mpsc::Sender<ThreadId>,
    release: Arc<AtomicBool>,
    /// What the stop says it will do about the daemon and a model's memory.
    kind: StopKind,
}

impl Stopper for StopperLog {
    fn stop_kind(&self) -> StopKind {
        self.kind
    }

    fn stop(&self, _timeout: Duration) -> Result<(), ShellError> {
        let _ = self.ran_on.send(thread::current().id());
        let waited = Instant::now();
        while !self.release.load(Ordering::SeqCst) && waited.elapsed() < PATIENCE {
            thread::sleep(Duration::from_millis(10));
        }
        if self.release.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(ShellError::window("the daemon did not answer the stop"))
        }
    }
}

#[test]
fn close_requested_hides_and_does_not_exit() {
    let (door, seen) = DoorLog::new("main");
    let prevented = OnceLock::<()>::new();
    close_requested(door.as_ref(), "main", &|| {
        let _ = prevented.set(());
    });

    assert!(prevented.get().is_some(), "the close was not prevented");
    assert!(
        waits_for(&seen, |asked| matches!(asked, Asked::Hide)),
        "the window was not hidden"
    );
    assert!(
        waits_for(&seen, |asked| matches!(
            asked,
            Asked::Noted {
                visible: false,
                focused: false
            }
        )),
        "the core was not told the window is off screen and unfocused"
    );
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Exit)),
        "closing the window must not exit the app"
    );
}

#[test]
fn a_window_that_is_not_the_main_one_closes_without_touching_the_process() {
    let (door, seen) = DoorLog::new("main");
    door.lifecycle.begin(); // a stop is under way: no close of any other window may speak for it
    let prevented = OnceLock::<()>::new();

    close_requested(door.as_ref(), "inspector", &|| {
        let _ = prevented.set(());
    });

    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Exit)),
        "a window the shell does not own closes for good: it never asks the process to leave"
    );
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Hide)),
        "the main window is not hidden by it"
    );
    assert!(
        prevented.get().is_none(),
        "and its own close is not prevented: that rule is the main window's"
    );
    assert!(
        !door.lifecycle.is_finished(),
        "the stop that is running is not marked over by a close of another window"
    );
}

#[test]
fn a_minimised_window_rests_and_is_not_on_screen_until_it_is_back() {
    let (door, seen) = DoorLog::new("main");
    for minimised in [true, false] {
        window_event(door.as_ref(), "main", WindowFact::Minimised(minimised));
        assert!(waits_for(
            &seen,
            |asked| matches!(asked, Asked::Rest { minimised: told } if *told == minimised)
        ));
        assert!(
            waits_for(
                &seen,
                |asked| matches!(asked, Asked::Noted { visible, .. } if *visible != minimised)
            ),
            "minimised {minimised}: the poller's pace follows"
        );
    }
}

#[test]
fn focus_and_visibility_events_feed_the_core() {
    let (door, seen) = DoorLog::new("main");
    window_event(door.as_ref(), "main", WindowFact::Focused(false));

    assert!(
        waits_for(&seen, |asked| matches!(
            asked,
            Asked::Noted {
                visible: true,
                focused: false
            }
        )),
        "a blur is told to the core, which slows the poller"
    );

    window_event(door.as_ref(), "inspector", WindowFact::Destroyed);
    assert!(
        not_waits_for(&seen, |asked| matches!(
            asked,
            Asked::Noted { visible: false, .. }
        )),
        "a window that is not the main one never slows the poll"
    );
}

#[test]
fn quit_runs_off_the_event_loop() {
    let (door, seen) = DoorLog::new("main");
    let (ran_on, where_ran) = channel();
    let release = Arc::new(AtomicBool::new(false));
    let stopper = Arc::new(StopperLog {
        ran_on,
        release: Arc::clone(&release),
        kind: StopKind::Plain,
    });

    let end = quit(
        Arc::clone(&door) as Arc<dyn Door>,
        Arc::clone(&stopper) as Arc<dyn Stopper>,
        TICK,
        BLANK,
    )
    .expect("the shell starts its own thread for a stop");
    let on = where_ran
        .recv_timeout(PATIENCE)
        .expect("the stop of the daemon never ran");
    assert_ne!(
        on,
        thread::current().id(),
        "the stop must not run on the thread that asked for it"
    );

    release.store(true, Ordering::SeqCst);
    end.join().expect("the quit thread panicked");
    assert!(
        waits_for(&seen, |asked| matches!(asked, Asked::Exit)),
        "the app leaves once the daemon is gone"
    );
}

#[test]
fn quit_progress_events_count_up() {
    let (door, seen) = DoorLog::new("main");
    let (ran_on, where_ran) = channel();
    let release = Arc::new(AtomicBool::new(false));
    let stopper = Arc::new(StopperLog {
        ran_on,
        release: Arc::clone(&release),
        kind: StopKind::Plain,
    });

    let end = quit(
        Arc::clone(&door) as Arc<dyn Door>,
        Arc::clone(&stopper) as Arc<dyn Stopper>,
        TICK,
        BLANK,
    )
    .expect("the shell starts its own thread for a stop");
    where_ran
        .recv_timeout(PATIENCE)
        .expect("the stop of the daemon never ran");

    // The runner reports one mark per whole second: two marks are the count, and they cost two
    // seconds of a bounded wait, not the 150 s of the real bound.
    let mut marks: Vec<u64> = Vec::new();
    let deadline = Instant::now() + PATIENCE;
    while marks.len() < 2 {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(asked) = seen.recv_timeout(left) else {
            break;
        };
        if let Asked::QuitProgress { elapsed_s, .. } = asked {
            marks.push(elapsed_s);
        }
    }
    assert!(
        marks.len() >= 2,
        "a stopping window must keep saying how long it takes: {marks:?}"
    );
    for pair in marks.windows(2) {
        assert!(pair[0] < pair[1], "the seconds do not count up: {marks:?}");
    }

    release.store(true, Ordering::SeqCst);
    end.join().expect("the quit thread panicked");
}

#[test]
fn the_watchdog_reports_when_app_ready_never_arrives() {
    let (door, seen) = DoorLog::new("main");
    let door = door.with_open_window();
    let started = Instant::now();
    let watchdog = Watchdog::started_at(started);

    watch_for_blank_window(door.as_ref(), &watchdog, started + BLANK / 2);
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "a page that has not passed its bound is not reported"
    );

    watch_for_blank_window(
        door.as_ref(),
        &watchdog,
        started + BLANK + Duration::from_secs(1),
    );
    let asked = seen
        .recv_timeout(PATIENCE)
        .expect("the blank window was not reported");
    let Asked::Notified { title, body } = asked else {
        panic!("the watchdog sends a notification and nothing else");
    };
    assert!(
        body.contains("WEBKIT_DISABLE_DMABUF_RENDERER=1"),
        "the words must name the escape hatch: {body}"
    );
    assert!(!title.is_empty(), "a notification needs a title");

    watch_for_blank_window(door.as_ref(), &watchdog, started + 3 * BLANK);
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "one report of a blank window is enough"
    );
}

#[test]
fn a_window_that_is_not_there_is_never_reported_blank() {
    let (door, seen) = DoorLog::new("main");
    let started = Instant::now();
    let watchdog = Watchdog::started_at(started);
    // the page never reported, and the window is gone: it was closed before it painted
    watch_for_blank_window(door.as_ref(), &watchdog, started + 30 * BLANK);
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "no window, no blank window"
    );

    let door = door.with_open_window();
    watch_for_blank_window(door.as_ref(), &watchdog, started + 30 * BLANK);
    assert!(
        waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "the same watchdog reports a window that is there and never painted: it was only stood \
         down, not spent"
    );
}

#[test]
fn a_ready_report_stops_the_watchdog() {
    let (door, seen) = DoorLog::new("main");
    let started = Instant::now();
    let watchdog = Watchdog::started_at(started);
    watchdog.reported();

    watch_for_blank_window(door.as_ref(), &watchdog, started + 30 * BLANK);
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "a page that painted is not a blank window"
    );
}

#[test]
fn closing_the_window_during_a_quit_only_hides_it() {
    let (door, seen) = DoorLog::new("main");
    assert!(!door.lifecycle.begin(), "the quit begins");
    let prevented = OnceLock::<()>::new();

    close_requested(door.as_ref(), "main", &|| {
        let _ = prevented.set(());
    });

    assert!(
        prevented.get().is_some(),
        "the close is prevented: the window stays, hidden"
    );
    assert!(
        waits_for(&seen, |asked| matches!(asked, Asked::Hide)),
        "the window is hidden to the tray"
    );
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Exit)),
        "a close must not turn a Quit into a Force stop: the process does not leave"
    );
    assert!(
        !door.lifecycle.is_finished(),
        "and the stop that was begun is not marked over by it"
    );
}

#[test]
fn an_exit_request_waits_for_a_stop_that_has_begun_and_passes_when_it_is_over() {
    let (door, _seen) = DoorLog::new("main");
    assert_eq!(
        exit_requested(door.as_ref(), ExitCause::Asked),
        ExitAction::Allow,
        "no stop is under way: nothing to wait for"
    );

    door.lifecycle.begin();
    assert_eq!(
        exit_requested(door.as_ref(), ExitCause::Asked),
        ExitAction::Hold,
        "a stop that has not reported holds the exit: the daemon must be gone first"
    );
    assert_eq!(
        exit_requested(door.as_ref(), ExitCause::LastWindowGone),
        ExitAction::Hold,
        "and so does the toolkit's own request when its last window went while the stop ran"
    );

    door.exit(); // the stop's own end: marks itself over, then asks for the exit
    assert_eq!(
        exit_requested(door.as_ref(), ExitCause::Asked),
        ExitAction::Allow,
        "the stop's own end passes"
    );
    assert_eq!(
        exit_requested(door.as_ref(), ExitCause::LastWindowGone),
        ExitAction::Allow,
        "and so does a last window that goes after the stop is over"
    );
}

#[test]
fn the_last_window_going_away_is_not_the_end_of_the_app() {
    let (door, _seen) = DoorLog::new("main");
    assert_eq!(
        exit_requested(door.as_ref(), ExitCause::LastWindowGone),
        ExitAction::Hold,
        "the webview is destroyed on every close: the toolkit's last-window rule would end the \
         app, and the tray is the app"
    );
    assert_eq!(
        exit_requested(door.as_ref(), ExitCause::Asked),
        ExitAction::Allow,
        "an exit the shell asked for itself is not the last-window rule"
    );
}

#[test]
fn a_destroyed_window_is_off_screen_and_tells_the_door_it_is_gone() {
    let (door, seen) = DoorLog::new("main");

    window_event(door.as_ref(), "main", WindowFact::Destroyed);

    assert!(
        waits_for(&seen, |asked| matches!(
            asked,
            Asked::Noted {
                visible: false,
                focused: false
            }
        )),
        "the poller slows to the pace of a window nobody sees"
    );
    assert!(
        waits_for(&seen, |asked| matches!(asked, Asked::Destroyed)),
        "a show that waited for the window to go can be carried out"
    );

    window_event(door.as_ref(), "inspector", WindowFact::Destroyed);
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Destroyed)),
        "a window the shell does not own is not the main window"
    );
}

/// A stop of `kind` and `bound` that the daemon answers once the test says so. The thread of the
/// stop, and the release.
fn running_stop(
    door: &Arc<DoorLog>,
    kind: StopKind,
    bound: Duration,
) -> (std::thread::JoinHandle<()>, Arc<AtomicBool>) {
    let (ran_on, where_ran) = channel();
    let release = Arc::new(AtomicBool::new(false));
    let stopper = Arc::new(StopperLog {
        ran_on,
        release: Arc::clone(&release),
        kind,
    });
    let end = quit(
        Arc::clone(door) as Arc<dyn Door>,
        stopper as Arc<dyn Stopper>,
        TICK,
        bound,
    )
    .expect("the shell starts its own thread for a stop");
    where_ran
        .recv_timeout(PATIENCE)
        .expect("the stop of the daemon never ran");
    (end, release)
}

#[test]
fn the_progress_of_a_stop_says_whether_it_saves_a_models_memory() {
    for (kind, saves) in [(StopKind::SavesMemory, true), (StopKind::Plain, false)] {
        let (door, seen) = DoorLog::new("main");
        let (end, release) = running_stop(&door, kind, BLANK);

        assert!(
            waits_for(&seen, |asked| matches!(
                asked,
                Asked::QuitProgress { saves_state, .. } if *saves_state == saves
            )),
            "{kind:?}: the window is told {saves} about a save, from the first second to the last"
        );

        release.store(true, Ordering::SeqCst);
        end.join().expect("the quit thread panicked");
    }
}

#[test]
fn a_force_stop_saves_nothing_and_says_so() {
    let (door, seen) = DoorLog::new("main");
    // the stop of a shell that would save: a zero bound is the Force stop, which asks of nothing
    let (end, release) = running_stop(&door, StopKind::SavesMemory, Duration::ZERO);

    assert!(
        waits_for(&seen, |asked| matches!(
            asked,
            Asked::QuitProgress {
                saves_state: false,
                ..
            }
        )),
        "a Force stop that carries the flag of a Quit would claim a save it cannot make"
    );

    release.store(true, Ordering::SeqCst);
    end.join().expect("the quit thread panicked");
}

#[test]
fn a_quit_that_leaves_the_daemon_alone_counts_no_seconds_of_a_stopping_service() {
    let (door, seen) = DoorLog::new("main");
    let (end, release) = running_stop(&door, StopKind::LeavesDaemon, BLANK);
    // the poller's join can take seconds: long enough for the first mark of a counting stop
    // negative assertion: bounded observation window of more than one whole second
    thread::sleep(Duration::from_millis(1300));
    release.store(true, Ordering::SeqCst);
    end.join().expect("the quit thread panicked");

    let told: Vec<Asked> = seen.try_iter().collect();
    assert!(
        told.iter()
            .all(|asked| !matches!(asked, Asked::QuitProgress { .. })),
        "the background service is not shutting down, and the window is not told that it is: {told:?}"
    );
    assert!(
        told.iter().any(|asked| matches!(asked, Asked::Exit)),
        "the app still leaves when the stop is over"
    );
}

#[test]
fn a_restarted_watchdog_awaits_the_report_of_the_new_page_and_forgets_the_old() {
    let (door, seen) = DoorLog::new("main");
    let door = door.with_open_window();
    let first = Instant::now();
    let watchdog = Watchdog::started_at(first);
    watchdog.reported();
    watch_for_blank_window(door.as_ref(), &watchdog, first + 30 * BLANK);
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "the first page painted"
    );

    let second = first + 31 * BLANK;
    watchdog.restart(second);
    watch_for_blank_window(door.as_ref(), &watchdog, second + BLANK / 2);
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "the new page has its bound too"
    );
    watch_for_blank_window(
        door.as_ref(),
        &watchdog,
        second + BLANK + Duration::from_secs(1),
    );
    assert!(
        waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "a new page that never paints is named, whatever the old one did"
    );

    // and the word said about it is said once; the page after that is a new page again
    watch_for_blank_window(door.as_ref(), &watchdog, second + 5 * BLANK);
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "one report of a blank window is enough"
    );
    let third = second + 6 * BLANK;
    watchdog.restart(third);
    watch_for_blank_window(
        door.as_ref(),
        &watchdog,
        third + BLANK + Duration::from_secs(1),
    );
    assert!(
        waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "and the next window that is built is watched again"
    );
}

#[test]
fn the_first_paint_watchdog_is_not_running_until_the_window_is_shown() {
    let (door, seen) = DoorLog::new("main");
    let door = door.with_open_window();
    let watchdog = Watchdog::new();
    assert!(!watchdog.is_running());
    let long_after = Instant::now() + 30 * BLANK;

    watch_for_blank_window(door.as_ref(), &watchdog, long_after);
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "a window that was never shown is not a blank window"
    );

    let shown = Instant::now();
    watchdog.start(shown);
    watchdog.start(shown + 5 * BLANK); // a later show does not move the clock
    assert!(watchdog.is_running());
    watch_for_blank_window(
        door.as_ref(),
        &watchdog,
        shown + BLANK + Duration::from_secs(1),
    );
    assert!(
        waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "the bound counts from the first show"
    );
}

#[test]
fn a_report_that_comes_before_the_first_show_is_remembered() {
    let (door, seen) = DoorLog::new("main");
    let watchdog = Watchdog::new();
    watchdog.reported();
    let shown = Instant::now();
    watchdog.start(shown);

    watch_for_blank_window(door.as_ref(), &watchdog, shown + 30 * BLANK);
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "a page that painted while hidden is not a blank window"
    );
}
