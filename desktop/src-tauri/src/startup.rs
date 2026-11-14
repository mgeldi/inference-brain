//! What a start that does not go through ends in: the decision, as data.
//!
//! The toolkit runs `setup` inside its event loop and ends the process with a panic if `setup`
//! returns an error. A person who starts the app from a launcher then sees nothing at all, which is
//! the opposite of what `docs/operation.md` promises: a start that cannot go on is answered with a
//! message. So `setup` never returns an error: it asks [`outcome`] what the failure means, says the
//! words (a notification, a dialog, one line on standard error) and asks the process to leave with
//! the status the outcome names.
//!
//! The decision is pure, so the rows of it are a table in `startup_tests.rs`: a lock held by the
//! tray app or another window, a socket a foreign process owns, a missing control binary, and the
//! session start that the toggle refuses (a plain leave, status 0, nothing to say).

use inference_brain::desktop::DesktopError;

use crate::text::{Lang, start_failure_words};

/// How a run that did not start leaves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Leave {
    /// The status of the process.
    pub code: i32,
    /// The title and the body to show; `None` for a leave that has nothing to say.
    pub words: Option<(String, String)>,
}

/// What a failure of the core's start means: the session start that "Start at login" refuses is a
/// plain leave, anything else a failure with the core's own words.
pub(crate) fn outcome(error: &DesktopError, lang: Lang) -> Leave {
    if matches!(error, DesktopError::AutostartDisabled) {
        return Leave {
            code: 0,
            words: None,
        };
    }
    Leave {
        code: 1,
        words: Some(start_failure_words(error, lang)),
    }
}
