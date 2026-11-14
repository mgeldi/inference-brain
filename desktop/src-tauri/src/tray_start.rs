//! A tray icon Windows did not take at the first ask (`Shell_NotifyIcon` answering
//! `ERROR_TIMEOUT`, os error 1460, while Explorer is busy after a sign-in or restarts) is asked
//! again, and the start does not end over it: the window opens, and while there is no icon a
//! close minimises the window instead of hiding it to a tray that is not there. The icon is asked
//! again in the background after each delay of [`RETRY_DELAYS`]; once it exists, a close hides to
//! it as always. An icon that later vanishes with an Explorer restart is put back by the tray
//! library itself, which answers Explorer's `TaskbarCreated` broadcast.
//!
//! The decisions are pure, so `tray_start_tests.rs` drives them with a tray maker that fails.

use std::time::Duration;

use crate::text::Lang;

/// The waits before each further attempt after the first one failed: about four minutes in all.
pub(crate) const RETRY_DELAYS: [Duration; 8] = [
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(15),
    Duration::from_secs(60),
    Duration::from_secs(150),
];

/// Asks `make` for the icon after each delay of [`RETRY_DELAYS`] (`wait` waits) until it answers
/// `true` or `still_wanted` says the run is over. Whether an icon was made.
pub(crate) fn keep_asking(
    make: &mut dyn FnMut() -> bool,
    wait: &mut dyn FnMut(Duration),
    still_wanted: &dyn Fn() -> bool,
) -> bool {
    for delay in RETRY_DELAYS {
        wait(delay);
        if !still_wanted() {
            return false;
        }
        if make() {
            return true;
        }
    }
    false
}

/// What a close of the main window does: hide it to the icon when there is one, minimise it when
/// there is none (a hidden window could not be reached again). A window beside the tray app has no
/// icon of its own and closes as it always did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Close {
    HideToTray,
    Minimise,
}

/// Whether the run has an icon to retreat to: its own, or (for a window beside the tray app) the
/// tray app's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    Present,
    Missing,
}

pub(crate) fn close_of(icon: Icon) -> Close {
    if icon == Icon::Present {
        Close::HideToTray
    } else {
        Close::Minimise
    }
}

/// Whether a run that was asked to start without a window (`--no-window`, `--autostart`) shows it
/// all the same: with no icon, a run with no window could not be reached at all.
pub(crate) fn window_despite_flags(icon: Icon) -> bool {
    icon == Icon::Missing
}

/// The notification of an icon that could not be made yet: the product's sentence, and the
/// system's own words beside it.
pub(crate) fn missing_words(error: &str, lang: Lang) -> (String, String) {
    match lang {
        Lang::En => (
            "Inference Brain is running without its tray icon".to_owned(),
            format!(
                "Windows did not take the tray icon yet; it is asked again in the background. Until then, closing the window minimises it. Windows said: {error}"
            ),
        ),
        Lang::De => (
            "Inference Brain läuft ohne Tray-Symbol".to_owned(),
            format!(
                "Windows hat das Tray-Symbol noch nicht angenommen; es wird im Hintergrund erneut angefragt. Bis dahin minimiert Schließen das Fenster. Meldung von Windows: {error}"
            ),
        ),
    }
}
