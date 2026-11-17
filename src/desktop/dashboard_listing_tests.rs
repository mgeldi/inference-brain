//! A dashboard event can go to the window without its model list: the list is 98 % of the
//! document, and a page that holds the list of the revision the document names needs only the
//! rest. What the event writes for each [`Listing`], and what the view leaves out.

use super::dashboard::DashboardView;
use super::events::{ConnectionState, DesktopEvent, Listing};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::sync::Arc;

fn answer(sampled_at_ms: u64) -> Value {
    json!({
        "status": { "state": "running" },
        "models": { "models": [{ "key": "m" }, { "key": "n" }] },
        "models_revision": 4,
        "gpu": { "power_draw_w": 120 },
        "sampled_at_ms": sampled_at_ms,
    })
}

fn event_of(document: &Value) -> DesktopEvent {
    DesktopEvent::Dashboard(Arc::new(
        DashboardView::from_body(&document.to_string()).expect("a dashboard document"),
    ))
}

#[test]
fn a_whole_dashboard_is_the_document_lent_as_it_stands() {
    let event = event_of(&answer(1_000));
    let payload = event
        .payload_listing(Listing::Whole)
        .expect("a payload for the whole document");
    assert!(
        matches!(payload, Cow::Borrowed(_)),
        "the whole document is lent, not copied"
    );
    assert_eq!(*payload, answer(1_000));
    assert_eq!(
        *event.payload_ref().expect("payload_ref"),
        answer(1_000),
        "payload_ref is the whole document"
    );
}

#[test]
fn a_dashboard_without_its_list_is_every_other_member_unchanged() {
    let event = event_of(&answer(1_000));
    let payload = event
        .payload_listing(Listing::Held)
        .expect("a payload without the list");
    let mut expected = answer(1_000);
    expected
        .as_object_mut()
        .expect("an object")
        .remove("models");
    assert_eq!(*payload, expected);
    assert!(
        payload.get("models").is_none(),
        "the key is absent, not null: the schema reads absent as `keep yours`"
    );
    assert_eq!(
        payload["models_revision"],
        json!(4),
        "the revision stays: it is how the page knows which list it keeps"
    );
}

#[test]
fn the_list_is_a_part_of_the_view_that_the_event_leaves_out_and_the_view_keeps() {
    let event = event_of(&answer(1_000));
    let DesktopEvent::Dashboard(view) = &event else {
        panic!("a dashboard");
    };
    let without = view.document_without_models();
    assert!(without.get("models").is_none());
    assert!(
        view.document().get("models").is_some(),
        "the view still holds its list: the mailbox, a command and the tray read it"
    );
    assert_eq!(event.models_revision(), Some(4));
}

#[test]
fn a_document_with_no_list_loses_nothing_when_it_is_written_without_one() {
    let event = event_of(&json!({ "sampled_at_ms": 1, "models_revision": 2 }));
    assert_eq!(
        *event.payload_listing(Listing::Held).expect("a payload"),
        json!({ "sampled_at_ms": 1, "models_revision": 2 }),
        "there is no member to leave out"
    );
}

#[test]
fn the_other_events_are_the_same_either_way_and_have_no_revision() {
    let event = DesktopEvent::Connection(ConnectionState::Lost);
    for listing in [Listing::Whole, Listing::Held] {
        assert_eq!(
            *event.payload_listing(listing).expect("a payload"),
            json!("lost")
        );
    }
    assert_eq!(event.models_revision(), None);
}

#[test]
fn a_dashboard_of_a_daemon_that_keeps_no_revision_says_none() {
    let event = event_of(&json!({ "models": { "models": [] }, "sampled_at_ms": 1 }));
    assert_eq!(event.models_revision(), None);
}
