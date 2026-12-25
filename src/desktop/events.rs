//! What the core publishes to the window, and the one door it publishes through.
//!
//! The window subscribes; it never asks. [`EventSink`] is that subscription: the Tauri shell
//! forwards every [`DesktopEvent`] it is given on the channel [`DesktopEvent::channel`] names, with
//! the bare payload [`DesktopEvent::payload`] writes — the shapes the webview's schemas read
//! (`desktop/ui/src/api/schemas.ts`), pinned by `fixture_contract_tests`. The five kinds are the
//! whole vocabulary: the dashboard, the product jobs, the state of the connection, what
//! the shell did to the window, and a notice a person should hear about. The countdown of a quit
//! is the shell's own (`ib://quit-progress`): the shell started the quit and knows when.
//!
//! The sink is told about every poll that answered. The one-slot mailbox of AD-5 is the core's:
//! a dashboard that arrives while a command has not read the last one replaces it there. Each
//! poll is still one `emit` (a poll is at most four a second), without a queue of its own: the
//! webview's store keeps the newest, so an unread snapshot is replaced in the page, never queued
//! in Rust. Whether the shell then sends one is its own rule (`desktop/src-tauri/src/sent.rs`): a
//! dashboard whose [`digest`](DesktopEvent::digest) is the one it sent last is not sent again.
//!
//! The dashboard is shared, not copied: the event holds the `Arc` of the view the mailbox holds,
//! and [`DesktopEvent::payload_ref`] lends its document to the shell, which hands it to the toolkit
//! as it stands.
//!
//! The model list is 98 % of that document and moves only when the daemon's `models_revision`
//! does, so the shell may leave it out for a page that already holds the list of that revision
//! ([`Listing::Held`], decided in `desktop/src-tauri/src/sent.rs`); the page keeps the list it has
//! and asks for the whole document by command when it sees a revision it holds no list for.
//!
//! No secret is ever a field of these: the gateway token has its own door (`token`), and the
//! types here are serializable for the webview, which is why `RevealedToken` is not.

use crate::product::{JobSnapshot, ProductSnapshot};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

/// Whether a dashboard goes out with its model list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listing {
    /// The document as the view holds it, the list in it.
    Whole,
    /// Without the `models` member: the page holds the list that `models_revision` names, and the
    /// webview's schema reads a dashboard with no list as "keep yours".
    Held,
}

/// The shell's subscription: one call per event, on the thread that produced it.
pub trait EventSink: Send + Sync {
    /// Publishes one event. An implementation must not block on the window: the poller has one
    /// thread and the paces of [`crate::desktop::poller::Paces`] depend on it.
    fn emit(&self, event: DesktopEvent);

    /// Nobody looks at the window now (it is off screen, or has been unfocused for a minute), or
    /// somebody does again: a shell whose webview can give memory back asks it to. Told once per
    /// change, on the poller's thread.
    fn rest(&self, _resting: bool) {}
}

/// One thing the window needs to know.
///
/// Not `Serialize` on purpose: a whole event would be externally tagged (`{"Connection":"lost"}`),
/// which is the shape of no channel. [`DesktopEvent::channel`] and [`DesktopEvent::payload`] are
/// the two halves of what goes out.
#[derive(Clone, Debug)]
pub enum DesktopEvent {
    /// The whole dashboard: the components the daemon serves, with an unchanged model list merged
    /// back in, so every event carries the list. The view is the one the mailbox holds.
    Dashboard(Arc<crate::desktop::dashboard::DashboardView>),
    /// The product service's state: its jobs, the catalog, who owns the supervisor.
    Product(Box<ProductSnapshot>),
    /// The jobs alone, while one runs and nothing else of the product's state moved: the window
    /// puts them into the snapshot it holds.
    ProductJobs(Vec<JobSnapshot>),
    /// Whether the daemon answers, stopped answering, or is gone.
    Connection(ConnectionState),
    /// What the shell did to the window, fed back so the poller can slow down.
    Window(WindowState),
    /// A change a person should hear about.
    Notice(Notice),
}

impl DesktopEvent {
    /// The channel of the webview this event goes out on.
    pub const fn channel(&self) -> &'static str {
        match self {
            Self::Dashboard(_) => "ib://dashboard",
            Self::Product(_) => "ib://product",
            Self::ProductJobs(_) => "ib://product-jobs",
            Self::Connection(_) => "ib://connection",
            Self::Window(_) => "ib://window",
            Self::Notice(_) => "ib://notice",
        }
    }

    /// Every channel an event goes out on, in the order of the variants.
    pub const CHANNELS: [&'static str; 6] = [
        "ib://dashboard",
        "ib://product",
        "ib://product-jobs",
        "ib://connection",
        "ib://window",
        "ib://notice",
    ];

    /// The bare payload of the channel: the dashboard document, the product snapshot, the word of
    /// the connection, the two facts of the window, or the notice with its `kind`.
    pub fn payload(&self) -> Result<Value, serde_json::Error> {
        self.payload_ref().map(Cow::into_owned)
    }

    /// [`payload`](Self::payload) without a copy where the event already holds it as a document:
    /// the dashboard's is lent as it stands, and every other kind is written (they are small).
    pub fn payload_ref(&self) -> Result<Cow<'_, Value>, serde_json::Error> {
        self.payload_listing(Listing::Whole)
    }

    /// [`payload_ref`](Self::payload_ref) with the choice of whether a dashboard carries its model
    /// list. Every other kind of event is the same either way.
    pub fn payload_listing(&self, listing: Listing) -> Result<Cow<'_, Value>, serde_json::Error> {
        Ok(match self {
            Self::Dashboard(view) if listing == Listing::Held => {
                Cow::Owned(view.document_without_models())
            }
            Self::Dashboard(view) => Cow::Borrowed(view.document()),
            Self::Product(snapshot) => Cow::Owned(serde_json::to_value(snapshot)?),
            Self::ProductJobs(jobs) => Cow::Owned(serde_json::to_value(jobs)?),
            Self::Connection(state) => Cow::Owned(serde_json::to_value(state)?),
            Self::Window(state) => Cow::Owned(serde_json::to_value(state)?),
            Self::Notice(notice) => Cow::Owned(serde_json::to_value(notice)?),
        })
    }

    /// The revision of the model list a dashboard carries; `None` for every other kind of event and
    /// for a daemon that keeps no revision.
    pub fn models_revision(&self) -> Option<u64> {
        match self {
            Self::Dashboard(view) => view.models_revision(),
            Self::Product(_)
            | Self::ProductJobs(_)
            | Self::Connection(_)
            | Self::Window(_)
            | Self::Notice(_) => None,
        }
    }

    /// A digest of the payload, for the kinds whose payload is big and recurs: the dashboard's is
    /// the hash of the daemon's answer it was made of ([`DashboardView::digest`]). Two events with
    /// the same digest carry the same payload; `None` says nothing, and the event is always sent.
    ///
    /// [`DashboardView::digest`]: crate::desktop::dashboard::DashboardView::digest
    pub fn digest(&self) -> Option<u64> {
        match self {
            Self::Dashboard(view) => view.digest(),
            Self::Product(_)
            | Self::ProductJobs(_)
            | Self::Connection(_)
            | Self::Window(_)
            | Self::Notice(_) => None,
        }
    }
}

/// The state of the connection to the daemon, as the page head says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionState {
    /// A poll answered.
    #[default]
    Connected,
    /// Three polls in a row answered nothing, and the daemon is not gone: one that answered
    /// before, or that this core holds.
    Lost,
    /// The daemon exited (no socket to answer, no child of ours left), or none has been there: a
    /// first run opens none until the setup has made a catalog, and says `Gone` at once.
    Gone,
}

impl ConnectionState {
    /// The word the webview's schema names.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Lost => "lost",
            Self::Gone => "gone",
        }
    }
}

impl std::fmt::Display for ConnectionState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The two facts of the window the shell reports: a compositor that moves a window to another
/// workspace says nothing, so the webview also stops on its own visibility change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowState {
    /// The window is on screen. A window closed to the tray is not.
    pub visible: bool,
    /// The window has the keyboard focus.
    pub focused: bool,
}

impl Default for WindowState {
    /// A window that is on screen and has the focus: what a shell that opened one reports.
    fn default() -> Self {
        Self {
            visible: true,
            focused: true,
        }
    }
}

/// A change the owner should hear about, in the tray's words.
///
/// On the wire it is an object with a snake_case `kind` and the fields of its variant
/// (`{"kind":"model_reloaded","model":"m"}`), which is how the webview's schema reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Notice {
    /// The model exited without a stop request, and the daemon left it stopped.
    ModelStoppedFromOutside { model: String },
    /// A model the daemon had to reload came back.
    ModelReloaded { model: String },
    /// The daemon stopped trying to bring a model back.
    ResumeGaveUp { model: String },
    /// A program asked for a model while the owner has loads paused. `client` is what it calls
    /// itself; left out of the wire when it says nothing.
    LoadRefusedByPause {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client: Option<String>,
    },
    /// The daemon stopped answering, and it is not ours to restart. `reason` is the headline of the
    /// last words a daemon this core started left in its log folder, when it left some of that
    /// run; left out of the wire when there is none.
    DaemonGone {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// The owner stopped the daemon, from here or from the command line.
    DaemonStoppedByUser,
    /// `ui.toml` could not be read; the defaults are in use and the file will be rewritten.
    PrefsRestored { path: PathBuf },
    /// A new gateway token is stored, and the daemon must restart to use it.
    TokenRegenerated,
    /// A poll answered with nothing usable; the last snapshot stays on screen.
    PollFailed { message: String },
    /// A download ended with its verified file in the models folder and no row for it in the
    /// catalog: `job` is the download, `file` the file's name without its folders. Told
    /// once per job by the core, whatever the window did in between; the library's words (which
    /// can hold the catalog's path) are not part of it.
    DownloadNotAdded { job: String, file: String },
    /// The daemon of the first model could not be started (the poller starts it by itself when the
    /// catalog first holds a model): `message` is the library's own sentence, which can hold a path
    /// or the daemon's last words. The shell notes it in `desktop.log`; the setup says it in its
    /// own plain words when the wait for the service runs out, and no toast repeats it.
    DaemonStartFailed { message: String },
    /// A newer version of the app is published. Told once per version.
    AppUpdateAvailable { version: String },
}

impl Notice {
    /// Whether a person who is not looking at the window should hear it (a system notification).
    /// A failed poll is a status — the connection state and the page head say it — a restored
    /// preferences file is told to the window that opened it, and a daemon that could not be started
    /// for the setup is said by the setup; the rest happened to the daemon or to a model, and the
    /// owner may be anywhere.
    pub const fn is_alert(&self) -> bool {
        !matches!(
            self,
            Self::PollFailed { .. } | Self::PrefsRestored { .. } | Self::DaemonStartFailed { .. }
        )
    }
}

impl Notice {
    /// Whether the tray app tells the owner of this one itself. A window that only sits beside the
    /// tray app (`DesktopCore::window_only`) does not send it a second time: the daemon's story
    /// (a model stopped, reloaded, given up on, the daemon gone) is the tray's to tell, and the
    /// window's own events (a download, a new token, a stop from here) are not.
    pub const fn is_told_by_the_tray_app(&self) -> bool {
        matches!(
            self,
            Self::ModelStoppedFromOutside { .. }
                | Self::ModelReloaded { .. }
                | Self::ResumeGaveUp { .. }
                | Self::LoadRefusedByPause { .. }
                | Self::DaemonGone { .. }
        )
    }
}

impl std::fmt::Display for Notice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ModelStoppedFromOutside { model } => {
                write!(
                    formatter,
                    "{model} stopped unexpectedly and remains stopped"
                )
            }
            Self::ModelReloaded { model } => write!(formatter, "{model} is loaded again"),
            Self::ResumeGaveUp { model } => {
                write!(
                    formatter,
                    "Inference Brain stopped trying to bring {model} back"
                )
            }
            Self::LoadRefusedByPause { client } => write!(
                formatter,
                "{} asked for a model while model loading is paused",
                client.as_deref().unwrap_or("a program")
            ),
            Self::DaemonGone { reason: None } => formatter.write_str("the daemon is gone"),
            Self::DaemonGone {
                reason: Some(reason),
            } => write!(formatter, "the daemon is gone: {reason}"),
            Self::DaemonStoppedByUser => formatter.write_str("the daemon was stopped"),
            Self::PrefsRestored { path } => write!(
                formatter,
                "the window preferences at {} could not be read; the defaults are in use",
                path.display()
            ),
            Self::TokenRegenerated => formatter.write_str(
                "a new gateway token is stored: restart the daemon so it uses the new value",
            ),
            Self::PollFailed { message } => {
                write!(formatter, "the last poll failed: {message}")
            }
            Self::DownloadNotAdded { file, .. } => write!(
                formatter,
                "{file} was downloaded, and it was not added to your models"
            ),
            Self::DaemonStartFailed { message } => {
                write!(formatter, "the daemon could not be started: {message}")
            }
            Self::AppUpdateAvailable { version } => {
                write!(formatter, "Inference Brain {version} is available")
            }
        }
    }
}

impl From<crate::app::model::Notice> for Notice {
    fn from(notice: crate::app::model::Notice) -> Self {
        match notice {
            crate::app::model::Notice::ModelStoppedFromOutside { model } => {
                Self::ModelStoppedFromOutside { model }
            }
            crate::app::model::Notice::ModelReloaded { model } => Self::ModelReloaded { model },
            crate::app::model::Notice::ResumeGaveUp { model } => Self::ResumeGaveUp { model },
            crate::app::model::Notice::LoadRefusedByPause { client } => {
                Self::LoadRefusedByPause { client }
            }
            crate::app::model::Notice::DaemonGone { reason } => Self::DaemonGone { reason },
        }
    }
}
