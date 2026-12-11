//! The tray as data: what the daemon's state shows, and the action every entry asks for.
//!
//! The tray app renders the same facts through `app::model::TrayModel` and `app::menu::menu_items`
//! for the D-Bus StatusNotifierItem. The desktop shell has a tray of its own (a toolkit object, not
//! a bus item), and it needs the same decisions without the bus: which entries are enabled, which
//! one is checked, and what a click means. So the menu is built here, from the same `TrayModel`,
//! and its entries name a [`TrayLabel`] — a key, never a sentence. The words belong to the shell
//! (`desktop/src-tauri/src/text.rs`: one table, English and German), and the click answers with a
//! [`TrayAction`] the shell carries out on [`super::core::DesktopCore`].
//!
//! Two entries the tray app has are not the shell's to offer: the hibernation limits, which the
//! window's own settings screen owns, and the raw control request. The hibernation submenu is one
//! entry here, the way the tray app opens the terminal's `ib hibernation settings`.
//!
//! Start at [`tray_state`]. No I/O and no window: a test hands a dashboard document in and reads
//! the entries out.

use super::dashboard::DashboardView;
use crate::app::model::{IconState, TrayModel};
use crate::protocol::models::ModelsDto;
use serde::Deserialize;
use std::collections::BTreeMap;

pub use crate::app::model::{LeaseLine, MemoryUse, StatusLabel, StatusLine};

/// The icon of the tray: the state of the daemon in one picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayIcon {
    /// Running, nothing loaded.
    Idle,
    /// A start, a stop or a switch is under way.
    Loading,
    /// A model answers.
    Ready,
    /// A model is asleep and can be woken.
    Sleeping,
    /// The GPU is lent to a lease holder.
    Lent,
    /// A model is there and not running.
    Error,
    /// No daemon.
    Gone,
}

impl From<IconState> for TrayIcon {
    fn from(state: IconState) -> Self {
        match state {
            IconState::Idle => Self::Idle,
            IconState::Loading => Self::Loading,
            IconState::Ready => Self::Ready,
            IconState::Sleeping => Self::Sleeping,
            IconState::Lent => Self::Lent,
            IconState::Error => Self::Error,
            IconState::Gone => Self::Gone,
        }
    }
}

impl TrayIcon {
    /// The stem of the committed state icon (`assets/tray/<stem>-<size>.png`).
    pub fn file_stem(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Loading => "loading",
            Self::Ready => "ready",
            Self::Sleeping => "sleeping",
            Self::Lent => "lent",
            Self::Error => "error",
            Self::Gone => "gone",
        }
    }
}

/// One entry of the tray menu, as a key the shell has words for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayLabel {
    /// The window, from the tray.
    OpenWindow,
    /// A terminal with the dashboard of the daemon.
    OpenDashboard,
    /// The daemon: none is running.
    StartDaemon,
    /// Load the model.
    StartModel,
    /// Stop the model.
    StopModel,
    /// Wake the model that sleeps.
    WakeModel,
    /// A reload waits for the card to settle: stop it.
    CancelReload,
    /// Stop and load the model again.
    RestartModel,
    /// Pause model loading.
    PauseModelLoading,
    /// The list of models on disk.
    Models,
    /// Take the GPU back from the holder that has the lease.
    TakeBackGpu,
    /// The limits of the hibernation, in the terminal.
    HibernationSettings,
    /// The folder of the logs.
    OpenLogs,
    /// Start the app when the session starts.
    StartAtLogin,
    /// Stop the daemon and leave.
    Quit,
}

impl TrayLabel {
    /// Every label the menu can carry: the shell's parity test walks this list, so a new entry has
    /// to be in it before it has words.
    pub const ALL: [Self; 15] = [
        Self::OpenWindow,
        Self::OpenDashboard,
        Self::StartDaemon,
        Self::StartModel,
        Self::StopModel,
        Self::WakeModel,
        Self::CancelReload,
        Self::RestartModel,
        Self::PauseModelLoading,
        Self::Models,
        Self::TakeBackGpu,
        Self::HibernationSettings,
        Self::OpenLogs,
        Self::StartAtLogin,
        Self::Quit,
    ];
}

/// What a click on an entry asks the shell to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayAction {
    /// Show the window and give it the focus.
    OpenWindow,
    /// A terminal with `ib tui` on the daemon's socket.
    OpenDashboard,
    /// A terminal with `ib hibernation settings`.
    OpenHibernationSettings,
    /// Start the daemon the shell owns (attach to one that answers, else spawn the idle one).
    StartDaemon,
    /// Load the model named: the one the tray shows as selected, or the one that was killed from
    /// outside and needs a fresh start.
    Start { model: String },
    /// Stop the model, or cancel a reload that waits.
    Stop,
    /// Stop and load the model again.
    Restart,
    /// Set whether the daemon may load a model.
    SetModelLoadingPaused(bool),
    /// Take the GPU back from the holder of a lease.
    RevokeLease,
    /// The folder of the logs, in the file manager.
    OpenLogs,
    /// Turn "Start at login" into the opposite of what it is.
    ToggleAutostart,
    /// Stop the daemon and leave.
    Quit,
}

/// One entry of the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayItem {
    /// A line between the groups.
    Separator,
    /// Words that answer no click: the status line, the lease line.
    Info(InfoLine),
    /// A click.
    Action {
        /// The key of the words.
        label: TrayLabel,
        /// Whether a click is accepted now.
        enabled: bool,
        /// What the click asks for.
        action: TrayAction,
    },
    /// A click that shows a state, such as "Start at login".
    Checked {
        /// The key of the words.
        label: TrayLabel,
        /// How the setting stands.
        checked: bool,
        /// Whether a click is accepted now.
        enabled: bool,
        /// What the click asks for.
        action: TrayAction,
    },
    /// The models on disk, one checked: the radio list of the tray app.
    Models {
        /// `(key, is the one the daemon runs)`, in the order the daemon lists them.
        entries: Vec<(String, bool)>,
        /// The name each key is shown by, where the catalog gives it one.
        names: BTreeMap<String, String>,
        /// Whether a choice is accepted now.
        enabled: bool,
    },
}

/// A line of the menu that answers no click, as data the shell writes in the owner's language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InfoLine {
    /// What the daemon runs and how it stands.
    Status(StatusLine),
    /// Who holds the GPU, and since when.
    Lease(LeaseLine),
}

impl InfoLine {
    /// The tray app's English words for it, for a log and a test.
    pub fn english(&self) -> String {
        match self {
            Self::Status(status) => status.english(),
            Self::Lease(lease) => lease.english(),
        }
    }
}

/// The whole tray: the icon, the words beside it, and the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayState {
    /// The icon of the state.
    pub icon: TrayIcon,
    /// The line the tooltip shows.
    pub tooltip: String,
    /// The status line, as the menu's first words, in English.
    pub status_line: String,
    /// The same line as data: the shell writes it in the owner's language.
    pub status: StatusLine,
    /// Whether a daemon answers.
    pub daemon_up: bool,
    /// Whether "Start at login" is on.
    pub autostart: bool,
    /// The menu, in order.
    pub items: Vec<TrayItem>,
}

/// The tray of a dashboard the poller answered with: the same `TrayModel` the tray app builds.
pub fn tray_state(view: &DashboardView, autostart: bool) -> TrayState {
    // the model list is most of the document: it is read where it stands, not copied out of it
    let models = view
        .part("models")
        .and_then(|part| ModelsDto::deserialize(part).ok());
    state_of(
        &TrayModel::from_snapshot(view.status(), view.part("gpu"), models.as_ref()),
        autostart,
    )
}

/// The tray of a run with no daemon to read: the state the tray app shows before one answers.
pub fn tray_state_without_daemon(autostart: bool) -> TrayState {
    state_of(&TrayModel::from_snapshot(None, None, None), autostart)
}

/// The menu of one `TrayModel`: the entries of the tray app's menu, in its order, with "Open
/// window" first, and the hibernation submenu reduced to the one entry the shell can answer — the
/// limits themselves are the window's settings screen, and the entry is offered only when the
/// daemon reports a policy, as the tray app's submenu is.
fn state_of(model: &TrayModel, autostart: bool) -> TrayState {
    let mut items = vec![
        action(TrayLabel::OpenWindow, true, TrayAction::OpenWindow),
        action(
            TrayLabel::OpenDashboard,
            model.daemon_up,
            TrayAction::OpenDashboard,
        ),
        TrayItem::Separator,
        TrayItem::Info(InfoLine::Status(model.status.clone())),
        TrayItem::Separator,
    ];
    items.extend(model_actions(model));
    items.push(TrayItem::Models {
        entries: model.model_entries.clone(),
        names: model.model_names.clone(),
        enabled: model.daemon_up && model.can_switch && !model.model_entries.is_empty(),
    });
    items.push(action(
        TrayLabel::RestartModel,
        model.can_switch && model.can_stop && !model.reload_pending && !model.sleeping,
        TrayAction::Restart,
    ));
    items.push(TrayItem::Checked {
        label: TrayLabel::PauseModelLoading,
        checked: model.model_loading_paused,
        enabled: model.daemon_up,
        action: TrayAction::SetModelLoadingPaused(!model.model_loading_paused),
    });
    items.extend(lease_actions(model));
    if model.hibernation_policy.is_some() {
        items.extend([
            TrayItem::Separator,
            action(
                TrayLabel::HibernationSettings,
                model.daemon_up,
                TrayAction::OpenHibernationSettings,
            ),
        ]);
    }
    items.extend([
        TrayItem::Separator,
        action(TrayLabel::OpenLogs, true, TrayAction::OpenLogs),
        TrayItem::Checked {
            label: TrayLabel::StartAtLogin,
            checked: autostart,
            enabled: true,
            action: TrayAction::ToggleAutostart,
        },
        TrayItem::Separator,
        action(TrayLabel::Quit, true, TrayAction::Quit),
    ]);
    TrayState {
        icon: model.icon.into(),
        tooltip: model.tooltip.clone(),
        status_line: model.status_line.clone(),
        status: model.status.clone(),
        daemon_up: model.daemon_up,
        autostart,
        items,
    }
}

fn action(label: TrayLabel, enabled: bool, action: TrayAction) -> TrayItem {
    TrayItem::Action {
        label,
        enabled,
        action,
    }
}

/// Start, wake, stop, cancel: the same branch the tray app's menu takes, in the same order.
fn model_actions(model: &TrayModel) -> Vec<TrayItem> {
    if !model.daemon_up {
        return vec![action(
            TrayLabel::StartDaemon,
            true,
            TrayAction::StartDaemon,
        )];
    }
    if model.sleeping && model.can_start {
        let key = start_key(model).unwrap_or_default();
        return vec![
            action(
                TrayLabel::WakeModel,
                !key.is_empty(),
                TrayAction::Start { model: key },
            ),
            action(TrayLabel::StopModel, model.can_stop, TrayAction::Stop),
        ];
    }
    if model.reload_pending {
        return vec![action(TrayLabel::CancelReload, true, TrayAction::Stop)];
    }
    if model.can_stop {
        return vec![action(TrayLabel::StopModel, true, TrayAction::Stop)];
    }
    let key = start_key(model).unwrap_or_default();
    vec![action(
        TrayLabel::StartModel,
        model.can_start && !key.is_empty(),
        TrayAction::Start { model: key },
    )]
}

/// The model a start means: the one that was killed from outside, else the one the tray shows as
/// selected, else the catalog's default: with nothing loaded the entry was greyed although
/// a default was set). `None` when the daemon names none of them: there is nothing to load, and the
/// entry is disabled rather than a click that answers with an unknown model.
fn start_key(model: &TrayModel) -> Option<String> {
    model
        .failed_model
        .clone()
        .or_else(|| {
            model
                .model_entries
                .iter()
                .find(|(_, selected)| *selected)
                .map(|(key, _)| key.clone())
        })
        .or_else(|| model.default_model.clone())
}

/// Who holds the GPU, and the one way to take it back.
fn lease_actions(model: &TrayModel) -> Vec<TrayItem> {
    let Some(lease) = &model.lease else {
        return Vec::new();
    };
    vec![
        TrayItem::Separator,
        TrayItem::Info(InfoLine::Lease(lease.clone())),
        action(TrayLabel::TakeBackGpu, true, TrayAction::RevokeLease),
    ]
}
