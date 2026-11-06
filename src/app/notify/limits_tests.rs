//! `take_action`: which button of which notification a click answers.
use super::*;

fn pending_with(id: u32) -> Pending {
    let pending: Pending = Arc::default();
    pending.lock_recover().insert(
        id,
        vec![
            ("start".to_string(), AppAction::Start),
            ("stop".to_string(), AppAction::Stop),
        ],
    );
    pending
}

#[test]
fn a_click_answers_with_the_action_of_the_button_it_pressed() {
    let pending = pending_with(7);

    assert_eq!(take_action(&pending, 7, "stop"), Some(AppAction::Stop));
}

#[test]
fn a_notification_is_forgotten_once_a_button_of_it_was_pressed() {
    let pending = pending_with(7);

    assert_eq!(take_action(&pending, 7, "start"), Some(AppAction::Start));

    assert!(pending.lock_recover().is_empty());
    assert_eq!(
        take_action(&pending, 7, "stop"),
        None,
        "the other button is gone too"
    );
}

#[test]
fn a_key_the_notification_never_offered_answers_nothing_but_still_forgets_it() {
    let pending = pending_with(7);

    assert_eq!(take_action(&pending, 7, "restart"), None);

    assert!(pending.lock_recover().is_empty());
}

#[test]
fn a_notification_nobody_asked_for_answers_nothing_and_leaves_the_others() {
    let pending = pending_with(7);

    assert_eq!(take_action(&pending, 8, "start"), None);

    assert_eq!(pending.lock_recover().len(), 1);
}
