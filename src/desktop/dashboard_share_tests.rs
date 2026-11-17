//! A dashboard view is made once and shared: the mailbox hands out the pointer, the event lends
//! the document, the status is decoded when the view is made, and the digest is the hash of the
//! daemon's answer.

use super::dashboard::DashboardView;
use super::events::{ConnectionState, DesktopEvent};
use super::poller::Mailbox;
use crate::protocol::status::ProcessState;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::sync::Arc;

/// An answer with a status, a model list and a clock, as the daemon writes it.
fn answer(sampled_at_ms: u64, state: &str) -> Value {
    json!({
        "status": { "state": state },
        "models": { "models": [{ "key": "m" }] },
        "models_revision": 4,
        "sampled_at_ms": sampled_at_ms,
    })
}

fn view_of(document: &Value) -> DashboardView {
    DashboardView::from_body(&document.to_string()).expect("a dashboard document")
}

#[test]
fn the_mailbox_hands_out_the_view_it_holds_not_a_copy_of_it() {
    let mailbox = Mailbox::default();
    let view = Arc::new(view_of(&answer(1, "running")));
    mailbox.publish(Arc::clone(&view));

    let first = mailbox.latest().expect("a view is held");
    let second = mailbox.latest().expect("and still held");
    assert!(Arc::ptr_eq(&first, &view), "the reader gets the held view");
    assert!(
        Arc::ptr_eq(&first, &second),
        "two reads answer the same allocation"
    );
    assert!(
        std::ptr::eq(first.document(), view.document()),
        "so they read one document"
    );
}

#[test]
fn a_dashboard_event_lends_the_document_it_holds() {
    let view = Arc::new(view_of(&answer(1, "running")));
    let event = DesktopEvent::Dashboard(Arc::clone(&view));

    let payload = event.payload_ref().expect("a payload");
    assert!(
        matches!(payload, Cow::Borrowed(_)),
        "the dashboard's payload is not copied"
    );
    assert!(
        std::ptr::eq(&*payload, view.document()),
        "it is the document of the view"
    );
    assert_eq!(
        event.payload().expect("the owned form"),
        *view.document(),
        "the owned payload says the same"
    );
}

#[test]
fn the_other_events_write_their_payload() {
    let event = DesktopEvent::Connection(ConnectionState::Lost);
    let payload = event.payload_ref().expect("a payload");
    assert!(matches!(payload, Cow::Owned(_)), "a word is made, not lent");
    assert_eq!(*payload, json!("lost"));
    assert_eq!(event.digest(), None, "only the dashboard has a digest");
}

#[test]
fn the_status_is_decoded_once_when_the_view_is_made() {
    let view = view_of(&answer(1, "running"));
    let first = view.status().expect("a status");
    let second = view.status().expect("the same status");
    assert!(
        std::ptr::eq(first, second),
        "every reader shares the decode"
    );
    assert_eq!(first.state, ProcessState::Running);

    let bare = view_of(&json!({ "models_revision": 1 }));
    assert!(
        bare.status().is_none(),
        "a document with no status has none"
    );
}

#[test]
fn a_view_that_cannot_decode_its_status_keeps_the_document_for_the_window() {
    let view = view_of(&json!({ "status": "not a status", "sampled_at_ms": 5 }));
    assert!(view.status().is_none(), "Rust reads nothing of it");
    assert_eq!(
        view.document()["status"],
        json!("not a status"),
        "the window reads the document as the daemon wrote it"
    );
}

#[test]
fn the_digest_is_the_hash_of_the_answer_and_only_for_an_answer_with_a_clock() {
    let one = answer(1_000, "running");
    assert!(view_of(&one).digest().is_some(), "an answer with a clock");
    assert_eq!(
        view_of(&one).digest(),
        view_of(&one).digest(),
        "the same answer, the same digest"
    );
    assert_ne!(
        view_of(&one).digest(),
        view_of(&answer(2_000, "running")).digest(),
        "the clock moved"
    );
    assert_ne!(
        view_of(&one).digest(),
        view_of(&answer(1_000, "stopped")).digest(),
        "the status moved with the clock where it was"
    );

    let mut clockless = one;
    clockless
        .as_object_mut()
        .expect("an object")
        .remove("sampled_at_ms");
    assert_eq!(
        view_of(&clockless).digest(),
        None,
        "no time of its own, no digest: it is always sent"
    );
    assert_eq!(
        DashboardView::from_json(&json!({ "sampled_at_ms": "soon" }))
            .expect("a document")
            .digest(),
        None,
        "a clock that is not a number is no clock"
    );
}

#[test]
fn a_document_made_from_json_has_the_digest_of_the_same_text() {
    let document = answer(1_000, "running");
    assert_eq!(
        DashboardView::from_json(&document)
            .expect("a document")
            .digest(),
        view_of(&document).digest(),
        "one document, one digest, whichever way it came in"
    );
}

#[test]
fn a_list_put_back_keeps_the_digest_and_the_status_of_the_answer_that_asked() {
    let held = Arc::new(view_of(&answer(1_000, "running")));
    let marker = json!({
        "status": { "state": "stopped" },
        "models": { "unchanged": true },
        "models_revision": 4,
        "sampled_at_ms": 2_000,
    });
    let answered = view_of(&marker);
    let digest = answered.digest();

    let merged = answered.merged_with(Some(&held)).expect("a list is held");
    assert_eq!(merged.digest(), digest, "the digest is the answer's own");
    assert_eq!(
        merged.status().map(|status| status.state),
        Some(ProcessState::Stopped),
        "the status is the newest answer's, not the held view's"
    );
    assert_eq!(
        merged.document()["models"],
        held.document()["models"],
        "the list is the held one"
    );
}

#[test]
fn a_marker_with_no_list_to_put_back_is_not_a_view() {
    let marker = json!({ "models": { "unchanged": true }, "sampled_at_ms": 2_000 });
    assert!(view_of(&marker).merged_with(None).is_none());
}

#[test]
fn a_view_serializes_as_its_document_and_compares_by_it() {
    let document = answer(1_000, "running");
    let view = view_of(&document);
    assert_eq!(serde_json::to_value(&view).expect("serializes"), document);
    assert_eq!(view, view_of(&document));
    assert_ne!(view, view_of(&answer(2_000, "running")));
}
