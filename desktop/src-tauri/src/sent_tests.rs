//! The rule of `sent`: a dashboard the window was sent as it stands is not sent again, and a
//! page that has painted is sent the document whole once more.
//!
//! First the rule alone, over views made the way the poller makes them (`DashboardView::from_body`,
//! whose digest is the hash of the answer), then through the shell, over a door that records, where
//! the rule meets `Shell::publish` and `app_ready`. `publish` hands an event to the door before it
//! returns, so what the door recorded is what was sent, with nothing to wait for.

use std::sync::Arc;

use inference_brain::desktop::events::{ConnectionState, WindowState};
use inference_brain::desktop::{DashboardView, DesktopEvent};
use serde_json::json;

use crate::commands::Bridge;
use crate::door_fixture_tests::{Asked, BoardLog, DoorLog};
use crate::sent::Sent;
use crate::shell::Shell;
use crate::window::Door;

/// The daemon's answer at `sampled_at_ms`, with a list of one model: what the poller reads. A
/// document that differs only in its clock is another document.
fn answer(sampled_at_ms: u64) -> DashboardView {
    DashboardView::from_json(&json!({
        "revision": sampled_at_ms,
        "sampled_at_ms": sampled_at_ms,
        "models_revision": 3,
        "models": { "models": [{ "key": "m" }] },
        "status": { "state": "running" },
    }))
    .expect("a dashboard document the test builds itself")
}

/// An answer that states no time of its own: an older daemon, or a fixture.
fn answer_without_a_clock() -> DashboardView {
    DashboardView::from_json(&json!({ "models_revision": 3, "models": { "models": [] } }))
        .expect("a dashboard document the test builds itself")
}

fn dashboard(view: DashboardView) -> DesktopEvent {
    DesktopEvent::Dashboard(Arc::new(view))
}

#[test]
fn the_first_dashboard_is_sent_and_the_same_one_again_is_not() {
    let sent = Sent::new();
    assert!(sent.is_news(&dashboard(answer(1_000))), "nothing was sent");
    assert!(
        !sent.is_news(&dashboard(answer(1_000))),
        "the window holds exactly this answer"
    );
    assert!(
        !sent.is_news(&dashboard(answer(1_000))),
        "and still holds it after a second look"
    );
}

#[test]
fn a_dashboard_that_moved_is_sent_and_so_is_one_that_moved_back() {
    let sent = Sent::new();
    assert!(sent.is_news(&dashboard(answer(1_000))));
    assert!(
        sent.is_news(&dashboard(answer(2_000))),
        "another answer: the clock moved"
    );
    assert!(
        sent.is_news(&dashboard(answer(1_000))),
        "the first document again is a change from the last one sent: the window shows the newer"
    );
    assert!(!sent.is_news(&dashboard(answer(1_000))));
}

#[test]
fn a_dashboard_that_states_no_time_is_always_sent() {
    let sent = Sent::new();
    assert_eq!(answer_without_a_clock().digest(), None);
    assert!(sent.is_news(&dashboard(answer_without_a_clock())));
    assert!(
        sent.is_news(&dashboard(answer_without_a_clock())),
        "the page counts time from the ticks of a document that has no clock"
    );
}

#[test]
fn a_dashboard_sent_with_no_digest_makes_the_next_one_with_a_digest_new() {
    let sent = Sent::new();
    assert!(sent.is_news(&dashboard(answer(1_000))));
    assert!(sent.is_news(&dashboard(answer_without_a_clock())));
    assert!(
        sent.is_news(&dashboard(answer(1_000))),
        "the window holds the document with no clock now, not the first one"
    );
}

#[test]
fn every_other_event_is_sent_and_leaves_what_the_window_holds_alone() {
    let sent = Sent::new();
    assert!(sent.is_news(&dashboard(answer(1_000))));
    for _ in 0..2 {
        assert!(sent.is_news(&DesktopEvent::Connection(ConnectionState::Lost)));
        assert!(sent.is_news(&DesktopEvent::Window(WindowState::default())));
    }
    assert!(
        !sent.is_news(&dashboard(answer(1_000))),
        "a connection that changed says nothing of the document the window holds"
    );
}

#[test]
fn a_window_that_holds_nothing_is_sent_the_dashboard_whole() {
    let sent = Sent::new();
    assert!(sent.is_news(&dashboard(answer(1_000))));
    assert!(!sent.is_news(&dashboard(answer(1_000))));
    // a second window, built after the first went away
    sent.forget();
    assert!(
        sent.is_news(&dashboard(answer(1_000))),
        "the new page has not been sent anything"
    );
    assert!(!sent.is_news(&dashboard(answer(1_000))));
}

fn shell_over(door: &Arc<DoorLog>) -> Arc<Shell> {
    Shell::new(
        Arc::clone(door) as Arc<dyn Door>,
        Arc::new(BoardLog::default()),
        Arc::clone(&door.lifecycle),
        None,
    )
}

/// The channels the shell has sent to the window so far, in order.
fn sent_so_far(seen: &std::sync::mpsc::Receiver<Asked>) -> Vec<String> {
    seen.try_iter()
        .filter_map(|fact| match fact {
            Asked::Emitted { channel, .. } => Some(channel),
            _ => None,
        })
        .collect()
}

#[test]
fn the_shell_sends_a_dashboard_once_while_it_stays_the_same() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    for _ in 0..3 {
        shell.publish(dashboard(answer(1_000)));
    }
    assert_eq!(
        sent_so_far(&seen),
        ["ib://dashboard"],
        "three polls of one answer are one event"
    );

    shell.publish(dashboard(answer(2_000)));
    shell.publish(dashboard(answer(1_000)));
    assert_eq!(
        sent_so_far(&seen),
        ["ib://dashboard", "ib://dashboard"],
        "a change and a change back are sent"
    );
}

#[test]
fn the_shell_sends_every_event_that_is_not_a_dashboard() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    shell.publish(DesktopEvent::Connection(ConnectionState::Lost));
    shell.publish(DesktopEvent::Connection(ConnectionState::Lost));
    assert_eq!(
        sent_so_far(&seen),
        ["ib://connection", "ib://connection"],
        "the poller tells a connection that changed; the shell holds nothing back of it"
    );
}

#[test]
fn a_page_that_reports_it_painted_is_sent_the_dashboard_it_may_have_missed() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    shell.publish(dashboard(answer(1_000)));
    shell.publish(dashboard(answer(1_000)));
    assert_eq!(sent_so_far(&seen), ["ib://dashboard"]);

    // the window is closed and built again: the new page reads the newest by command, listens, and
    // reports; what was sent before its listeners were attached never reached it
    shell
        .app_ready()
        .expect("the shell answers a page that painted");
    shell.publish(dashboard(answer(1_000)));
    assert_eq!(
        sent_so_far(&seen),
        ["ib://dashboard"],
        "the same document goes to the new page once"
    );
    shell.publish(dashboard(answer(1_000)));
    assert!(
        sent_so_far(&seen).is_empty(),
        "and then it holds it as well"
    );
}
