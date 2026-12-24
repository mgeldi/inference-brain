//! The poller's pure parts: the pace table and the one-slot mailbox. No daemon, no socket, no
//! thread: they build on every target.

use super::dashboard::DashboardView;
use super::events::WindowState;
use super::poller::{FOCUS_SLOW_AFTER, Mailbox, Paces, WindowCell};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn the_pace_table_is_the_documented_one() {
    let documented = Paces::DOCUMENTED;
    assert_eq!(documented.normal, Duration::from_secs(1));
    assert_eq!(documented.live, Duration::from_millis(250));
    assert_eq!(documented.aside, Duration::from_secs(2));
    assert_eq!(documented.hidden, Duration::from_secs(5));
    let visible = WindowState::default();
    let hidden = WindowState {
        visible: false,
        focused: false,
    };
    let blurred = WindowState {
        visible: true,
        focused: false,
    };
    let just = Duration::from_secs(10);
    let long = Duration::from_secs(61);
    assert_eq!(documented.for_window(visible, true, just), documented.live);
    assert_eq!(
        documented.for_window(visible, false, just),
        documented.normal
    );
    assert_eq!(
        documented.for_window(blurred, true, just),
        documented.live,
        "a window blurred for under a minute keeps the live pace"
    );
    assert_eq!(
        documented.for_window(blurred, true, long),
        documented.normal,
        "a running answer watched on a second screen keeps moving"
    );
    assert_eq!(
        documented.for_window(blurred, false, long),
        documented.aside
    );
    assert_eq!(documented.for_window(hidden, true, long), documented.hidden);
}

#[test]
fn a_window_rests_off_screen_or_after_a_minute_without_the_focus() {
    let mut cell = WindowCell::default();
    assert!(!cell.is_resting(), "a window that is looked at");
    let blurred = WindowState {
        visible: true,
        focused: false,
    };
    cell.set(blurred);
    assert!(!cell.is_resting(), "a glance at another window");
    cell.blurred_at = Instant::now().checked_sub(FOCUS_SLOW_AFTER);
    assert!(cell.blurred_at.is_none() || cell.is_resting());
    cell.set(WindowState::default());
    assert!(!cell.is_resting(), "looked at again");
    cell.set(WindowState {
        visible: false,
        focused: false,
    });
    assert!(cell.is_resting(), "off screen, at once");
}

#[test]
fn an_unread_snapshot_is_replaced_not_queued() {
    let mailbox = Mailbox::default();
    mailbox.publish(Arc::new(view(1)));
    mailbox.publish(Arc::new(view(2)));
    let newest = mailbox.latest().expect("a snapshot is there");
    assert_eq!(
        newest.models_revision(),
        Some(2),
        "the newest stands; the unread one is gone"
    );
    assert_eq!(
        mailbox.take().expect("the slot answers").models_revision(),
        Some(2)
    );
    assert!(mailbox.take().is_none(), "the slot is one deep, no queue");
}

/// A view whose model list carries the given revision.
fn view(revision: u64) -> DashboardView {
    let body = format!(r#"{{"models":{{"models":[]}},"models_revision":{revision}}}"#);
    DashboardView::from_body(&body).expect("a dashboard document")
}

#[test]
fn a_poll_that_answers_unchanged_still_carries_the_card_of_that_poll() {
    // The list is held back and put back from the view the window holds; the card stands
    // beside `gpu`, outside the list, so the merged view has the card of the poll that answered.
    let held = DashboardView::from_body(
        r#"{"models":{"models":[{"key":"a"}],"fit_machine":{"gpu_budget_mib":30000}},
            "models_revision":3,"fit_machine":{"gpu_budget_mib":30000,"gpu_total_mib":32000}}"#,
    )
    .expect("a dashboard document");
    let poll = DashboardView::from_body(
        r#"{"models":{"unchanged":true},"models_revision":3,
            "fit_machine":{"gpu_budget_mib":24000,"gpu_total_mib":32000}}"#,
    )
    .expect("a dashboard document");
    let merged = poll.merged_with(Some(&held)).expect("a list to put back");
    assert_eq!(
        merged.component("models").expect("the list")["models"][0]["key"],
        "a",
        "the list is the one the window holds"
    );
    let card = merged.component("fit_machine").expect("the card");
    assert_eq!(card["gpu_budget_mib"], 24_000, "the card is the poll's");
    assert_eq!(card["gpu_total_mib"], 32_000);
}
