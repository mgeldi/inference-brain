//! The poller: one thread, the TUI's dashboard contract, the connection states and the paces.

use super::daemon_fixture_tests::{
    Answers, FakeDaemon, Harness, RecordingSink, dashboard_document, dashboard_document_live,
    dashboard_with, http_reply,
};
use super::events::{ConnectionState, EventSink, Notice, WindowState};
use super::poller::{Mailbox, Paces, Poller, PollerOptions, WindowCell};
use crate::sync::LockExt;
use crate::testkit::{PATIENCE, wait_until};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A poller over a fake daemon, with the paces of the test and the mailbox it publishes to.
struct Running {
    fake: FakeDaemon,
    sink: Arc<RecordingSink>,
    mailbox: Arc<Mailbox>,
    poller: Poller,
    window: Arc<Mutex<WindowCell>>,
    // last: the temporary directory holds the socket, and a fake daemon must be stopped before
    // its files go away
    harness: Harness,
}

impl Running {
    fn new(label: &str, paces: Paces) -> Self {
        let harness = Harness::new(label);
        let fake = FakeDaemon::serving(&harness, Answers::up());
        let sink = RecordingSink::shared();
        let options = PollerOptions::of(
            harness.socket.clone(),
            Arc::clone(&sink) as Arc<dyn EventSink>,
            paces,
        );
        let window = Arc::clone(&options.window);
        let mailbox = Arc::clone(&options.mailbox);
        let poller = Poller::start(options);
        Self {
            harness,
            fake,
            sink,
            mailbox,
            poller,
            window,
        }
    }

    fn show(&self, state: WindowState) {
        self.window.lock_recover().set(state);
    }

    fn script(&self, answers: Answers) {
        self.fake.set_answers(answers);
    }

    /// The dashboard events the sink saw, in order.
    fn published(&self) -> usize {
        self.sink
            .events()
            .iter()
            .filter(|event| matches!(event, super::events::DesktopEvent::Dashboard(_)))
            .count()
    }
}

impl Running {
    /// Ends the thread, so a count of the polls and a count of the events are read of a loop that
    /// cannot move between the two reads.
    fn halt(&self) {
        self.poller.stop();
    }

    /// Asks for the next poll now: the window changed, and a shell says so after every such fact.
    fn wake(&self) {
        self.poller.wake_now();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.poller.stop();
    }
}

/// Quick paces for a test that watches the polls. The hidden pace stays the documented five
/// seconds, so a hidden window is proven by what does not happen in a short window.
fn quick() -> Paces {
    Paces {
        live: Duration::from_millis(20),
        normal: Duration::from_millis(20),
        ..Paces::DOCUMENTED
    }
}

#[test]
fn models_unchanged_marker_is_merged_so_every_event_has_the_full_list() {
    let run = Running::new("poller-merge", quick());
    run.script(Answers {
        dashboards: vec![
            dashboard_document("full"),
            dashboard_document("unchanged"),
            dashboard_document("unchanged"),
        ],
        ..Answers::default()
    });
    run.fake.wait_for_polls(3);
    // The fake counts a poll when it answers; the poller publishes the event a moment later.
    wait_until("three views in the sink", PATIENCE, || {
        run.sink.views().len() >= 3
    });
    let views = run.sink.views();
    assert!(views.len() >= 3, "one event per poll, saw {}", views.len());
    for (index, view) in views.iter().enumerate().take(3) {
        assert!(
            view.component("models")
                .is_some_and(|models| models.get("models").is_some()),
            "poll {index} published the whole list, not the marker: {:?}",
            view.component("models")
        );
    }
    assert_eq!(
        views[1].component("models"),
        views[0].component("models"),
        "an unchanged answer replaced the list the client holds"
    );
}

#[test]
fn one_dashboard_event_per_poll() {
    let run = Running::new("poller-one", quick());
    run.fake.wait_for_polls(3);
    run.halt();
    assert_eq!(
        run.published(),
        run.fake.polls(),
        "the sink saw {} events for {} polls",
        run.published(),
        run.fake.polls()
    );
}

#[test]
fn a_hidden_window_polls_at_the_slow_pace() {
    let run = Running::new("poller-pace", quick());
    run.fake.wait_for_polls(3);
    let before = run.fake.polls();
    run.show(WindowState {
        visible: false,
        focused: false,
    });
    // negative assertion: bounded observation window (the hidden pace is five seconds)
    std::thread::sleep(Duration::from_millis(300));
    let extra = run.fake.polls() - before;
    assert!(
        extra <= 1,
        "a hidden window polled {extra} times in 300 ms, not at the five second pace"
    );
    run.show(WindowState::default());
    run.wake();
    run.fake.wait_for_polls(before + 3);
}

#[test]
fn a_reply_that_is_not_json_is_a_failed_poll_not_a_panic() {
    let run = Running::new("poller-not-json", quick());
    let watching = Arc::clone(&run.mailbox);
    wait_until("the first view in the mailbox", PATIENCE, move || {
        watching.latest().is_some()
    });
    let good = run.mailbox.latest().expect("the first view is published");
    run.script(Answers {
        dashboard_raw: Some(http_reply(200, "this is not json")),
        ..run.fake.answers()
    });
    run.fake.wait_for_polls(3);
    assert!(
        run.sink
            .notices()
            .iter()
            .any(|notice| matches!(notice, Notice::PollFailed { .. })),
        "a failed poll says so: {:?}",
        run.sink.notices()
    );
    assert_eq!(
        run.published(),
        1,
        "a failed poll publishes no dashboard event"
    );
    assert_eq!(
        run.mailbox.latest().as_ref(),
        Some(&good),
        "the newest view a client can read stays the last good one"
    );
    run.script(Answers::default());
    run.fake.wait_for_polls(5);
    assert!(run.published() >= 2, "the polls recover");
}

#[test]
fn three_missed_pings_emit_connection_lost_and_a_later_answer_emits_connected() {
    let run = Running::new("poller-lost", quick());
    run.fake.wait_for_polls(1);
    let sink = Arc::clone(&run.sink);
    wait_until(
        "the first answer as a connection event",
        PATIENCE,
        move || !sink.connections().is_empty(),
    );
    assert_eq!(
        run.sink.connections(),
        vec![ConnectionState::Connected],
        "the first answer says connected"
    );
    run.fake.go_offline();
    wait_until("three missed pings", PATIENCE, || {
        run.sink.connections().contains(&ConnectionState::Lost)
    });
    assert_eq!(
        run.sink.connections(),
        vec![ConnectionState::Connected, ConnectionState::Lost],
        "three misses say lost once, not on every poll"
    );
    run.fake.come_online();
    assert!(
        run.harness.socket.exists(),
        "the daemon of a lost connection is back on its socket"
    );
    wait_until("a later answer", PATIENCE, || {
        run.sink.connections().last() == Some(&ConnectionState::Connected)
    });
}

#[test]
fn the_poll_carries_the_gui_poll_tag() {
    let run = Running::new("poller-tag", quick());
    run.fake.wait_for_polls(2);
    run.halt();
    let tagged = run
        .fake
        .requests()
        .iter()
        .filter(|request| request.starts_with("GET /dashboard"))
        .filter(|request| request.contains("X-Inference-Brain-Client: gui-poll"))
        .count();
    assert_eq!(
        tagged,
        run.fake.polls(),
        "every poll names itself `gui-poll`"
    );
    let separate_reads = run
        .fake
        .requests()
        .iter()
        .filter(|request| request.starts_with("GET /status"))
        .count();
    assert_eq!(
        separate_reads, 0,
        "the poller reads the aggregate, not the ten routes"
    );
}

#[test]
fn a_request_in_flight_polls_at_the_live_pace() {
    let run = Running::new(
        "poller-live",
        Paces {
            live: Duration::from_millis(20),
            normal: Duration::from_millis(500),
            ..Paces::DOCUMENTED
        },
    );
    run.script(Answers {
        dashboards: vec![dashboard_document_live()],
        ..Answers::default()
    });
    run.fake.wait_for_polls(3);
    run.show(WindowState {
        visible: true,
        focused: false,
    });
    let before = run.fake.polls();
    // negative assertion: bounded observation window (a window blurred for under a minute keeps
    // the live pace; the slow pace is five seconds)
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        run.fake.polls() >= before + 2,
        "a window that lost focus under a minute ago keeps the live pace"
    );
}

/// The request heads of the dashboard polls the fake saw, in order.
fn poll_requests(run: &Running) -> Vec<String> {
    run.fake
        .requests()
        .iter()
        .filter(|request| request.starts_with("GET /dashboard"))
        .filter_map(|request| request.lines().next().map(str::to_owned))
        .collect()
}

#[test]
fn a_poll_names_the_revision_it_holds() {
    let run = Running::new("poller-revision", quick());
    run.script(Answers {
        dashboards: vec![dashboard_document("full"), dashboard_document("unchanged")],
        ..Answers::default()
    });
    run.fake.wait_for_polls(3);
    run.halt();
    let heads = poll_requests(&run);
    assert!(
        heads[0].starts_with("GET /dashboard HTTP"),
        "the first poll holds nothing and asks for the whole list: {}",
        heads[0]
    );
    assert!(
        heads[1..]
            .iter()
            .all(|head| head.starts_with("GET /dashboard?models_rev=7 ")),
        "every later poll names the revision it holds: {heads:?}"
    );
}

#[test]
fn after_a_failed_poll_the_next_asks_for_the_whole_list() {
    let run = Running::new("poller-after-failure", quick());
    run.fake.wait_for_polls(2);
    run.fake.go_offline();
    let sink = Arc::clone(&run.sink);
    wait_until("a failed poll", PATIENCE, move || {
        sink.notices()
            .iter()
            .any(|notice| matches!(notice, Notice::PollFailed { .. }))
    });
    let before = poll_requests(&run).len();
    run.fake.come_online();
    run.fake.wait_for_polls(run.fake.polls() + 1);
    let heads = poll_requests(&run);
    assert!(
        heads[before].starts_with("GET /dashboard HTTP"),
        "a daemon that came back may be another build: the first poll holds nothing: {}",
        heads[before]
    );
}

#[test]
fn an_unchanged_marker_with_no_list_to_put_back_is_asked_again_not_published() {
    let run = Running::new("poller-marker-alone", quick());
    run.script(Answers {
        dashboards: vec![dashboard_document("unchanged"), dashboard_document("full")],
        ..Answers::default()
    });
    run.fake.wait_for_polls(2);
    run.halt();
    for (index, view) in run.sink.views().iter().enumerate() {
        assert!(
            view.component("models")
                .is_some_and(|models| models.get("models").is_some()),
            "event {index} carries the marker, not a list"
        );
    }
    assert!(
        !run.sink.views().is_empty(),
        "the second answer, with the list, is published"
    );
    let heads = poll_requests(&run);
    assert!(
        heads[1].starts_with("GET /dashboard HTTP"),
        "the repair asks for the whole list: {}",
        heads[1]
    );
}

#[test]
fn a_status_that_does_not_decode_is_not_a_daemon_gone() {
    let run = Running::new("poller-bad-status", quick());
    run.fake.wait_for_polls(2);
    let broken = dashboard_with(r#"{"state":"running","pid":"not a number"}"#, "full");
    run.script(Answers {
        dashboards: vec![broken],
        ..Answers::default()
    });
    let polls = run.fake.polls();
    run.fake.wait_for_polls(polls + 3);
    run.halt();
    assert!(
        !run.sink
            .notices()
            .iter()
            .any(|notice| matches!(notice, Notice::DaemonGone { .. })),
        "a daemon that answers is not gone: {:?}",
        run.sink.notices()
    );
}

#[test]
fn a_daemon_that_keeps_no_revision_is_not_polled_at_the_live_pace() {
    let run = Running::new(
        "poller-live-no-revision",
        Paces {
            live: Duration::from_millis(20),
            normal: Duration::from_millis(400),
            ..Paces::DOCUMENTED
        },
    );
    // a request in flight, and a document that carries no `models_revision`: every fast poll
    // would bring the whole model list, so the fast pace is not worth it
    let bare = dashboard_document_live().replace(r#""models_revision":7,"#, "");
    assert!(!bare.contains("models_revision"));
    run.script(Answers {
        dashboards: vec![bare],
        ..Answers::default()
    });
    run.fake.wait_for_polls(2);
    let before = run.fake.polls();
    // negative assertion: bounded observation window (the normal pace is 400 ms)
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        run.fake.polls() - before <= 1,
        "a daemon without a revision was polled {} times in 300 ms",
        run.fake.polls() - before
    );
}
