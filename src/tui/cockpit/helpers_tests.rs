//! The helpers the cockpit's pop-ups and views share: the save toast, the one-line field's
//! keys and the electricity price read-out.

use super::app_tests::{RUNNING, cockpit, fresh, render};
use super::overlays::{FieldKey, field_key};
use super::state::ToastKind;
use crate::tui::error::failure_with_text;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::io;

#[test]
fn cockpit_saved_builds_success_and_error_toasts() {
    let mut cockpit = fresh();

    cockpit.saved("models comparison pinned", Ok::<(), io::Error>(()));
    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(
        (toast.text.as_str(), toast.kind),
        ("✓ models comparison pinned", ToastKind::Success)
    );
    assert!(toast.expires.is_some(), "a success clears itself");

    // The reason is whatever the writer gave, cut to its first line; the error stays.
    let denied = io::Error::new(
        io::ErrorKind::PermissionDenied,
        "write /x/tui.toml: permission denied\nsecond line",
    );
    cockpit.saved("models comparison pinned", Err(denied));
    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(
        (toast.text.as_str(), toast.kind),
        (
            "✕ models comparison pinned, not saved: write /x/tui.toml: permission denied…",
            ToastKind::Error
        )
    );
    assert_eq!(toast.expires, None, "an error stays until it is dismissed");

    // A reason that is already text reads the same.
    cockpit.saved("electricity price cleared", Err("disk full"));
    assert_eq!(
        cockpit.toast.as_ref().map(|toast| toast.text.as_str()),
        Some("✕ electricity price cleared, not saved: disk full")
    );
    assert!(cockpit.dirty, "the footer is redrawn");
}

#[test]
fn the_two_preferences_say_what_they_saved_and_keep_it_for_the_session() {
    let mut cockpit = cockpit(RUNNING);

    cockpit.comparison_pin_saved(false, Ok(()));
    assert!(!cockpit.comparison_pinned);
    assert_eq!(
        cockpit.toast.as_ref().map(|toast| toast.text.as_str()),
        Some("✓ models comparison unpinned")
    );

    let colors = cockpit.settings.colors.clone();
    cockpit.colors_saved(&colors, Err(failure_with_text("no space")));
    assert_eq!(
        cockpit.toast.as_ref().map(|toast| toast.text.as_str()),
        Some("✕ colours not saved: no space")
    );
}

// ---- the one-line field ------------------------------------------------------------------

fn digits(ch: char, text: &str) -> Option<char> {
    let _ = text;
    ch.is_ascii_digit().then_some(ch)
}

fn press(code: KeyCode, text: &mut String, invalid: &mut bool, limit: usize) -> FieldKey {
    field_key(
        KeyEvent::new(code, KeyModifiers::NONE),
        text,
        invalid,
        limit,
        digits,
    )
}

#[test]
fn a_field_takes_what_it_accepts_up_to_its_limit() {
    let (mut text, mut invalid) = (String::new(), false);
    for (ch, wanted) in [
        ('1', FieldKey::Edited),
        ('x', FieldKey::Ignored),
        ('2', FieldKey::Edited),
        ('3', FieldKey::Edited),
        ('4', FieldKey::Ignored),
    ] {
        let outcome = press(KeyCode::Char(ch), &mut text, &mut invalid, 3);
        assert_eq!(outcome, wanted, "{ch}");
    }
    assert_eq!(text, "123", "a letter and a fourth digit are refused");
}

#[test]
fn a_field_judges_nothing_itself() {
    let (mut text, mut invalid) = ("12".to_string(), true);

    // Enter and Esc are for the caller; the text and the verdict on it are left alone.
    assert_eq!(
        press(KeyCode::Enter, &mut text, &mut invalid, 3),
        FieldKey::Submit
    );
    assert_eq!(
        press(KeyCode::Esc, &mut text, &mut invalid, 3),
        FieldKey::Cancel
    );
    assert_eq!((text.as_str(), invalid), ("12", true));

    // An edit takes the verdict back, the way both fields always did.
    assert_eq!(
        press(KeyCode::Backspace, &mut text, &mut invalid, 3),
        FieldKey::Edited
    );
    assert_eq!((text.as_str(), invalid), ("1", false));
    invalid = true;
    assert_eq!(
        press(KeyCode::Char('5'), &mut text, &mut invalid, 3),
        FieldKey::Edited
    );
    assert_eq!((text.as_str(), invalid), ("15", false));

    // Any other key is none of the field's business.
    assert_eq!(
        press(KeyCode::Left, &mut text, &mut invalid, 3),
        FieldKey::Ignored
    );
}

#[test]
fn a_chord_is_not_text_for_a_field() {
    for modifier in [
        KeyModifiers::CONTROL,
        KeyModifiers::ALT,
        KeyModifiers::SUPER,
    ] {
        let (mut text, mut invalid) = ("1".to_string(), false);
        for code in [
            KeyCode::Char('2'),
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Backspace,
        ] {
            let outcome = field_key(
                KeyEvent::new(code, modifier),
                &mut text,
                &mut invalid,
                3,
                digits,
            );
            assert_eq!(outcome, FieldKey::Ignored, "{modifier:?} {code:?}");
        }
        assert_eq!(text, "1");
    }
    // Shift is how a capital letter is typed: it is text.
    let (mut text, mut invalid) = (String::new(), false);
    let outcome = field_key(
        KeyEvent::new(KeyCode::Char('7'), KeyModifiers::SHIFT),
        &mut text,
        &mut invalid,
        3,
        digits,
    );
    assert_eq!((outcome, text.as_str()), (FieldKey::Edited, "7"));
}

// ---- the electricity price read-out ------------------------------------------------------

#[test]
fn the_price_reads_the_daemons_tariff_in_settings_and_in_tune() {
    let mut tuned = cockpit(RUNNING);
    // The fixture's daemon holds the price; the rows show it.
    tuned.handle_key(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE));
    let tune = render(&tuned, 140, 50);
    assert!(
        tune.contains("€0.32/kWh   p edits it in Settings"),
        "{tune}"
    );

    // `p` opens Settings on the price with its field open; Esc closes the field only.
    tuned.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
    tuned.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    let settings = render(&tuned, 140, 50);
    assert!(settings.contains("€0.32/kWh   ⏎ edits it"), "{settings}");

    // Without a tariff the rows say `not set`.
    let mut value: serde_json::Value = serde_json::from_str(RUNNING).unwrap();
    value["energy"]["tariff"] = serde_json::Value::Null;
    let mut unset = cockpit(&value.to_string());
    unset.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));
    let settings = render(&unset, 140, 50);
    assert!(
        settings.contains("not set   ⏎ sets it: cost then shows in SESSION"),
        "{settings}"
    );
}
