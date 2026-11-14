//! The tray start's decisions, driven with a tray maker that fails.

use std::cell::Cell;
use std::time::Duration;

use crate::text::Lang;
use crate::tray_start::{
    Close, Icon, RETRY_DELAYS, close_of, keep_asking, missing_words, window_despite_flags,
};

#[test]
fn an_icon_windows_refuses_twice_is_made_at_the_third_ask_after_short_waits() {
    let (asked, waited) = (Cell::new(0), Cell::new(Duration::ZERO));
    let made = keep_asking(
        &mut || {
            asked.set(asked.get() + 1);
            asked.get() == 3
        },
        &mut |delay| waited.set(waited.get() + delay),
        &|| true,
    );
    assert!(made);
    assert_eq!(asked.get(), 3);
    assert_eq!(waited.get(), Duration::from_millis(3_500));
}

#[test]
fn an_icon_that_never_comes_is_asked_for_every_delay_and_the_run_goes_on() {
    let asked = Cell::new(0);
    let mut fail = || {
        asked.set(asked.get() + 1);
        false
    };
    assert!(!keep_asking(&mut fail, &mut |_| {}, &|| true));
    assert_eq!(asked.get(), RETRY_DELAYS.len());
    // A run that ends stops asking.
    let asked = Cell::new(0);
    let mut fail = || {
        asked.set(asked.get() + 1);
        false
    };
    assert!(!keep_asking(&mut fail, &mut |_| {}, &|| false));
    assert_eq!(asked.get(), 0);
}

#[test]
fn without_an_icon_a_close_minimises_and_a_windowless_start_shows_its_window() {
    assert_eq!(close_of(Icon::Present), Close::HideToTray);
    assert_eq!(close_of(Icon::Missing), Close::Minimise);
    assert!(window_despite_flags(Icon::Missing));
    assert!(!window_despite_flags(Icon::Present));
}

#[test]
fn the_notice_says_the_product_s_sentence_with_the_system_s_words() {
    let raw = "tray icon error: Dieser Vorgang wurde wegen Zeitüberschreitung zurückgegeben. (os error 1460)";
    for lang in [Lang::De, Lang::En] {
        let (title, body) = missing_words(raw, lang);
        assert!(!title.is_empty());
        assert!(body.ends_with(raw), "{body}");
    }
}
