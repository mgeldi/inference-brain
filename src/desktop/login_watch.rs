//! What the shell may say of "Start at login", looked at again every time it is asked.
//!
//! The setting is `app.toml`'s `autostart`; what makes it true is the product's own entry in the
//! session's autostart directory, in place, switched on and starting a program that is there. Both
//! can change without this process: the tray app beside the window toggles the setting and removes
//! the entry, a desktop tool switches the entry off, a person deletes it. So the watch keeps no
//! answer. [`LoginWatch::shown`] reads the setting from `app.toml` again (keeping the last value
//! when the file cannot be read) and looks at the entry (`app::autostart::shown`, which never
//! writes), at every poll, and the toggles of this process record their value here when they
//! succeed. Start at [`LoginWatch::shown`].
//!
//! It also says when the entry cannot start anything: a session that runs no XDG autostart
//! entries (`platform::session`) is told to the window with the line to add to the compositor's
//! own startup list ([`LoginWatch::manual`], `manual_start`). [`LoginWatch::apply`] puts all three
//! facts on a snapshot, for the poller and for the core's own `product_snapshot`.

use super::manual_start::manual_start;
use super::open::LoginTarget;
use crate::app::autostart::{self, Issue, Origin, Shown};
use crate::platform::session::{Session, Support, support_of};
use crate::product::{AutostartIssue, ManualStart, ProductSnapshot};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// The setting of one run and the entry it stands on.
#[derive(Debug)]
pub(crate) struct LoginWatch {
    /// The `app.toml` of this run: where the setting is read from.
    app_config: PathBuf,
    /// The directory of the entry.
    dir: PathBuf,
    /// What the entry starts.
    target: LoginTarget,
    /// The setting as the last read or toggle says.
    setting: AtomicBool,
    /// The session the entry is read by.
    session: Session,
}

impl LoginWatch {
    pub(crate) fn new(
        app_config: PathBuf,
        dir: PathBuf,
        target: LoginTarget,
        setting: bool,
    ) -> Self {
        Self {
            app_config,
            dir,
            target,
            setting: AtomicBool::new(setting),
            session: Session::system(),
        }
    }

    /// The same watch in a session of a test's own: the real one is never read in a test process.
    pub(crate) fn in_session(mut self, session: Session) -> Self {
        self.session = session;
        self
    }

    /// What may be claimed now: on only when the setting is on and the entry is in place.
    pub(crate) fn shown(&self) -> Shown {
        if let Some(setting) = autostart::setting_in(&self.app_config) {
            self.setting.store(setting, Ordering::SeqCst);
        }
        autostart::shown(
            self.setting.load(Ordering::SeqCst),
            &self.dir,
            &self.target.start(),
        )
    }

    /// The line to add to the compositor's own startup list, while the session is known to run no
    /// XDG autostart entries. `None` where the entry works, where that cannot be told, and for a
    /// copy that runs from a build folder: its path would be in a startup list that outlives it.
    pub(crate) fn manual(&self) -> Option<ManualStart> {
        let start = self.target.start();
        if start.origin == Origin::BuildFolder {
            return None;
        }
        let reading = self.session.current();
        (support_of(&reading) == Support::NotRun).then(|| manual_start(&reading, &start))
    }

    /// Puts what may be said of "Start at login" on `snapshot`: whether it is on, why not, and
    /// what to add by hand.
    pub(crate) fn apply(&self, snapshot: &mut ProductSnapshot) {
        let shown = self.shown();
        snapshot.autostart_enabled = shown.on;
        snapshot.autostart_issue = shown.issue.map(AutostartIssue::from);
        snapshot.autostart_manual = self.manual();
    }

    /// A toggle of this process went through: the setting is `enabled`.
    pub(crate) fn recorded(&self, enabled: bool) {
        self.setting.store(enabled, Ordering::SeqCst);
    }
}

impl From<Issue> for AutostartIssue {
    fn from(issue: Issue) -> Self {
        match issue {
            Issue::ForeignEntry => Self::ForeignEntry,
            Issue::BuildFolder => Self::BuildFolder,
            Issue::Disabled => Self::Disabled,
            Issue::Missing => Self::Missing,
        }
    }
}
