//! The rules of `sent`: a dashboard the window was sent as it stands is not sent again, a dashboard
//! whose model list the window holds goes without the list, and a page that has painted is sent the
//! document whole, list included, once more.
//!
//! First the rules alone, over views made the way the poller makes them (`DashboardView::from_body`,
//! whose digest is the hash of the answer), then through the shell, over a door that records, where
//! the rules meet `Shell::publish` and `app_ready`. `publish` hands an event to the door before it
//! returns, so what the door recorded is what was sent, with nothing to wait for.

use std::sync::Arc;

use inference_brain::desktop::events::{ConnectionState, WindowState};
use inference_brain::desktop::{DashboardView, DesktopEvent, Listing};
use serde_json::{Value, json};

use crate::commands::Bridge;
use crate::door_fixture_tests::{Asked, BoardLog, DoorLog};
use crate::sent::{Sending, Sent};
use crate::shell::Shell;
use crate::window::Door;

/// The daemon's answer at `sampled_at_ms`, with a list of one model at revision 3: what the poller
/// reads. A document that differs only in its clock is another document.
fn answer(sampled_at_ms: u64) -> DashboardView {
    answer_at(sampled_at_ms, 3)
}

/// The same at the revision `models_revision`: the daemon's list moved.
fn answer_at(sampled_at_ms: u64, models_revision: u64) -> DashboardView {
    DashboardView::from_json(&json!({
        "revision": sampled_at_ms,
        "sampled_at_ms": sampled_at_ms,
        "models_revision": models_revision,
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

/// An answer of a daemon that keeps no revision of its list.
fn answer_without_a_revision(sampled_at_ms: u64) -> DashboardView {
    DashboardView::from_json(&json!({
        "sampled_at_ms": sampled_at_ms,
        "models": { "models": [{ "key": "m" }] },
        "status": { "state": "running" },
    }))
    .expect("a dashboard document the test builds itself")
}

fn dashboard(view: DashboardView) -> DesktopEvent {
    DesktopEvent::Dashboard(Arc::new(view))
}

#[test]
fn the_first_dashboard_is_sent_whole_and_the_same_one_again_is_not_sent() {
    let sent = Sent::new();
    assert_eq!(
        sent.route(&dashboard(answer(1_000))),
        Sending::Whole,
        "nothing was sent: the list goes with it"
    );
    assert_eq!(
        sent.route(&dashboard(answer(1_000))),
        Sending::Nothing,
        "the window holds exactly this answer"
    );
    assert_eq!(
        sent.route(&dashboard(answer(1_000))),
        Sending::Nothing,
        "and still holds it after a second look"
    );
}

#[test]
fn a_dashboard_that_moved_is_sent_and_so_is_one_that_moved_back() {
    let sent = Sent::new();
    assert_eq!(sent.route(&dashboard(answer(1_000))), Sending::Whole);
    assert_eq!(
        sent.route(&dashboard(answer(2_000))),
        Sending::WithoutList,
        "another answer (the clock moved) of the list the window holds"
    );
    assert_eq!(
        sent.route(&dashboard(answer(1_000))),
        Sending::WithoutList,
        "the first document again is a change from the last one sent: the window shows the newer"
    );
    assert_eq!(sent.route(&dashboard(answer(1_000))), Sending::Nothing);
}

#[test]
fn a_dashboard_that_states_no_time_is_always_sent() {
    let sent = Sent::new();
    assert_eq!(answer_without_a_clock().digest(), None);
    assert_ne!(
        sent.route(&dashboard(answer_without_a_clock())),
        Sending::Nothing
    );
    assert_ne!(
        sent.route(&dashboard(answer_without_a_clock())),
        Sending::Nothing,
        "the page counts time from the ticks of a document that has no clock"
    );
}

#[test]
fn a_dashboard_sent_with_no_digest_makes_the_next_one_with_a_digest_new() {
    let sent = Sent::new();
    assert_ne!(sent.route(&dashboard(answer(1_000))), Sending::Nothing);
    assert_ne!(
        sent.route(&dashboard(answer_without_a_clock())),
        Sending::Nothing
    );
    assert_ne!(
        sent.route(&dashboard(answer(1_000))),
        Sending::Nothing,
        "the window holds the document with no clock now, not the first one"
    );
}

#[test]
fn every_other_event_is_sent_and_leaves_what_the_window_holds_alone() {
    let sent = Sent::new();
    assert_eq!(sent.route(&dashboard(answer(1_000))), Sending::Whole);
    for _ in 0..2 {
        assert_eq!(
            sent.route(&DesktopEvent::Connection(ConnectionState::Lost)),
            Sending::Whole
        );
        assert_eq!(
            sent.route(&DesktopEvent::Window(WindowState::default())),
            Sending::Whole
        );
    }
    assert_eq!(
        sent.route(&dashboard(answer(1_000))),
        Sending::Nothing,
        "a connection that changed says nothing of the document the window holds"
    );
    assert_eq!(
        sent.route(&dashboard(answer(2_000))),
        Sending::WithoutList,
        "nor of its list"
    );
}

#[test]
fn a_window_that_holds_nothing_is_sent_the_dashboard_whole() {
    let sent = Sent::new();
    assert_eq!(sent.route(&dashboard(answer(1_000))), Sending::Whole);
    assert_eq!(sent.route(&dashboard(answer(1_000))), Sending::Nothing);
    // a second window, built after the first went away
    sent.forget();
    assert_eq!(
        sent.route(&dashboard(answer(1_000))),
        Sending::Whole,
        "the new page has not been sent anything, the list least of all"
    );
    assert_eq!(sent.route(&dashboard(answer(1_000))), Sending::Nothing);
    assert_eq!(sent.route(&dashboard(answer(2_000))), Sending::WithoutList);
}

#[test]
fn the_list_goes_again_whenever_its_revision_is_not_the_one_sent_last() {
    let sent = Sent::new();
    assert_eq!(sent.route(&dashboard(answer_at(1_000, 3))), Sending::Whole);
    assert_eq!(
        sent.route(&dashboard(answer_at(2_000, 3))),
        Sending::WithoutList
    );
    assert_eq!(
        sent.route(&dashboard(answer_at(3_000, 4))),
        Sending::Whole,
        "the daemon's list moved"
    );
    assert_eq!(
        sent.route(&dashboard(answer_at(4_000, 4))),
        Sending::WithoutList
    );
    assert_eq!(
        sent.route(&dashboard(answer_at(5_000, 3))),
        Sending::Whole,
        "a revision that is not the last one is another list, even a lower number: a daemon that \
         restarted keeps its own count"
    );
}

#[test]
fn a_dashboard_with_no_revision_always_carries_its_list() {
    let sent = Sent::new();
    for at in [1_000, 2_000, 3_000] {
        assert_eq!(
            sent.route(&dashboard(answer_without_a_revision(at))),
            Sending::Whole,
            "there is nothing to say the page holds this list"
        );
    }
    assert_eq!(
        sent.route(&dashboard(answer_at(4_000, 3))),
        Sending::Whole,
        "a revision after a document with none is a first"
    );
    assert_eq!(
        sent.route(&dashboard(answer_without_a_revision(5_000))),
        Sending::Whole
    );
    assert_eq!(
        sent.route(&dashboard(answer_at(6_000, 3))),
        Sending::Whole,
        "and the revision seen before the document with none is forgotten"
    );
}

#[test]
fn a_held_back_dashboard_changes_nothing_of_what_the_page_is_known_to_hold() {
    let sent = Sent::new();
    assert_eq!(sent.route(&dashboard(answer_at(1_000, 3))), Sending::Whole);
    assert_eq!(
        sent.route(&dashboard(answer_at(1_000, 3))),
        Sending::Nothing
    );
    assert_eq!(
        sent.route(&dashboard(answer_at(2_000, 3))),
        Sending::WithoutList
    );
}

#[test]
fn only_a_dashboard_without_its_list_is_written_without_it() {
    assert_eq!(Sending::Whole.listing(), Listing::Whole);
    assert_eq!(Sending::WithoutList.listing(), Listing::Held);
    assert_eq!(Sending::Nothing.listing(), Listing::Whole);
}

fn shell_over(door: &Arc<DoorLog>) -> Arc<Shell> {
    Shell::new(
        Arc::clone(door) as Arc<dyn Door>,
        Arc::new(BoardLog::default()),
        Arc::clone(&door.lifecycle),
        None,
    )
}

/// The channels and payloads the shell has sent to the window so far, in order.
fn sent_so_far(seen: &std::sync::mpsc::Receiver<Asked>) -> Vec<(String, Value)> {
    seen.try_iter()
        .filter_map(|fact| match fact {
            Asked::Emitted { channel, payload } => Some((channel, payload)),
            _ => None,
        })
        .collect()
}

/// The channels alone.
fn channels(sent: &[(String, Value)]) -> Vec<&str> {
    sent.iter().map(|(channel, _)| channel.as_str()).collect()
}

/// Whether a dashboard payload carries the model list.
fn carries_the_list(payload: &Value) -> bool {
    payload.get("models").is_some()
}

#[test]
fn the_shell_sends_a_dashboard_once_while_it_stays_the_same() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    for _ in 0..3 {
        shell.publish(dashboard(answer(1_000)));
    }
    assert_eq!(
        channels(&sent_so_far(&seen)),
        ["ib://dashboard"],
        "three polls of one answer are one event"
    );

    shell.publish(dashboard(answer(2_000)));
    shell.publish(dashboard(answer(1_000)));
    assert_eq!(
        channels(&sent_so_far(&seen)),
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
        channels(&sent_so_far(&seen)),
        ["ib://connection", "ib://connection"],
        "the poller tells a connection that changed; the shell holds nothing back of it"
    );
}

#[test]
fn the_first_dashboard_a_page_is_sent_carries_the_list_and_the_next_ones_do_not() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    for at in [1_000, 2_000, 3_000] {
        shell.publish(dashboard(answer(at)));
    }
    let sent = sent_so_far(&seen);
    assert_eq!(sent.len(), 3, "each clock is a document of its own");
    assert!(carries_the_list(&sent[0].1), "the first goes with its list");
    assert_eq!(sent[0].1, answer(1_000).document().clone());
    for (_, payload) in &sent[1..] {
        assert!(!carries_the_list(payload), "the page holds the list");
    }
    let mut leaner = answer(2_000).document().clone();
    leaner.as_object_mut().expect("an object").remove("models");
    assert_eq!(
        sent[1].1, leaner,
        "everything but the list is in it: the revision, the status, the clock"
    );
}

#[test]
fn a_dashboard_whose_list_moved_carries_it_again() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    shell.publish(dashboard(answer_at(1_000, 3)));
    shell.publish(dashboard(answer_at(2_000, 3)));
    shell.publish(dashboard(answer_at(3_000, 4)));
    shell.publish(dashboard(answer_at(4_000, 4)));
    let listed: Vec<bool> = sent_so_far(&seen)
        .iter()
        .map(|(_, payload)| carries_the_list(payload))
        .collect();
    assert_eq!(listed, [true, false, true, false]);
}

#[test]
fn every_dashboard_of_a_daemon_with_no_revision_carries_its_list() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    for at in [1_000, 2_000, 3_000] {
        shell.publish(dashboard(answer_without_a_revision(at)));
    }
    let sent = sent_so_far(&seen);
    assert_eq!(sent.len(), 3);
    assert!(sent.iter().all(|(_, payload)| carries_the_list(payload)));
}

#[test]
fn a_page_that_reports_it_painted_is_sent_the_dashboard_it_may_have_missed() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    shell.publish(dashboard(answer(1_000)));
    shell.publish(dashboard(answer(1_000)));
    assert_eq!(channels(&sent_so_far(&seen)), ["ib://dashboard"]);

    // the window is closed and built again: the new page reads the newest by command, listens, and
    // reports; what was sent before its listeners were attached never reached it
    shell
        .app_ready()
        .expect("the shell answers a page that painted");
    shell.publish(dashboard(answer(1_000)));
    let after = sent_so_far(&seen);
    assert_eq!(
        channels(&after),
        ["ib://dashboard"],
        "the same document goes to the new page once"
    );
    assert!(carries_the_list(&after[0].1), "and with its list");
    shell.publish(dashboard(answer(1_000)));
    assert!(
        sent_so_far(&seen).is_empty(),
        "and then it holds it as well"
    );
}

#[test]
fn each_page_that_reports_gets_a_list_of_its_own_and_so_does_a_reload() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    let mut at = 1_000;
    let mut next = |shell: &Shell| {
        at += 1_000;
        shell.publish(dashboard(answer(at)));
    };
    next(&shell);
    next(&shell);
    // the first page reports; then a second window (or the same page loaded again) does
    for report in 0..3 {
        shell.app_ready().expect("a page painted");
        next(&shell);
        next(&shell);
        let sent = sent_so_far(&seen);
        let listed: Vec<bool> = sent
            .iter()
            .map(|(_, payload)| carries_the_list(payload))
            .collect();
        let expected: &[bool] = if report == 0 {
            &[true, false, true, false]
        } else {
            &[true, false]
        };
        assert_eq!(
            listed, expected,
            "after report {report}: the first dashboard goes whole, the next without the list"
        );
    }
}
