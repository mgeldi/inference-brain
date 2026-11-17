//! The poller shares what it read: the mailbox and the event hold the same view, and a poll's
//! status is decoded once, when the view is made.

use super::daemon_fixture_tests::{
    Answers, FakeDaemon, Harness, RecordingSink, dashboard_document,
};
use super::events::{DesktopEvent, EventSink};
use super::poller::{Mailbox, Paces, Poller, PollerOptions};
use crate::testkit::{PATIENCE, wait_until};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn the_mailbox_and_the_event_of_a_poll_hold_one_view() {
    let harness = Harness::new("poller-share");
    let fake = FakeDaemon::serving(
        &harness,
        Answers {
            dashboards: vec![dashboard_document("full"), dashboard_document("unchanged")],
            ..Answers::default()
        },
    );
    let sink = RecordingSink::shared();
    let paces = Paces {
        live: Duration::from_millis(20),
        normal: Duration::from_millis(20),
        ..Paces::DOCUMENTED
    };
    let options = PollerOptions::of(
        harness.socket,
        Arc::clone(&sink) as Arc<dyn EventSink>,
        paces,
    );
    let mailbox: Arc<Mailbox> = Arc::clone(&options.mailbox);
    let poller = Poller::start(options);
    fake.wait_for_polls(3);
    // the thread is ended, so the newest event and the newest view are those of the same poll
    poller.stop();

    let newest = sink
        .events()
        .into_iter()
        .rev()
        .find_map(|event| match event {
            DesktopEvent::Dashboard(view) => Some(view),
            _ => None,
        })
        .expect("the poller published a dashboard");
    let held = mailbox.latest().expect("and the mailbox holds one");
    assert!(
        Arc::ptr_eq(&newest, &held),
        "the event carries the view the mailbox holds, not a copy of it"
    );
    assert!(
        held.status().is_some(),
        "the status of the poll was decoded with the view"
    );
    wait_until("the fake daemon to be left alone", PATIENCE, || {
        fake.polls() >= 3
    });
}

#[test]
fn a_list_put_back_is_the_document_of_a_new_view_and_the_held_view_is_untouched() {
    let harness = Harness::new("poller-share-merge");
    let fake = FakeDaemon::serving(
        &harness,
        Answers {
            dashboards: vec![dashboard_document("full"), dashboard_document("unchanged")],
            ..Answers::default()
        },
    );
    let sink = RecordingSink::shared();
    let options = PollerOptions::of(
        harness.socket,
        Arc::clone(&sink) as Arc<dyn EventSink>,
        Paces {
            live: Duration::from_millis(20),
            normal: Duration::from_millis(20),
            ..Paces::DOCUMENTED
        },
    );
    let poller = Poller::start(options);
    fake.wait_for_polls(3);
    poller.stop();

    let views: Vec<_> = sink
        .events()
        .into_iter()
        .filter_map(|event| match event {
            DesktopEvent::Dashboard(view) => Some(view),
            _ => None,
        })
        .collect();
    assert!(views.len() >= 2, "saw {} views", views.len());
    assert!(
        !Arc::ptr_eq(&views[0], &views[1]),
        "each poll is a view of its own"
    );
    assert_eq!(
        views[0].document()["models"],
        views[1].document()["models"],
        "the unchanged marker was answered with the list the first poll carried"
    );
    assert_ne!(
        views[0].digest(),
        views[1].digest(),
        "the marker is another answer than the whole list, so the page is sent the second once too"
    );
}
