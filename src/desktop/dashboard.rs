//! What the daemon's dashboard and its gateway read mean to the shell.
//!
//! [`DashboardView`] is one poll's answer: the document the daemon served, kept as JSON, with the
//! `{"unchanged": true}` marker of an unchanged model list merged back into the list the window
//! already holds — so every view the shell publishes carries the whole inventory. A component with
//! a type of its own (`status`) is decoded for the Rust side of the shell, **once**, when the view
//! is made; the rest are the daemon's documents as the webview's schema reads them, which is the
//! departure from style rule 9 registered in `docs/development/style.md#exceptions`.
//!
//! A view is shared, never copied: the mailbox, the event and the tray hold the same `Arc` of it
//! (`poller::Mailbox`), and the event sends the document by reference ([`DashboardView::document`]).
//! Its [`digest`](DashboardView::digest) is a hash of the daemon's answer, which the shell compares
//! with the last one it sent so that a document the page already holds is not sent again.
//!
//! [`GatewayInfo`] is `GET /gateway`: the port, its mode, and whether the bind reaches the
//! network. The bearer token is never in that read (the daemon's own test pins it), and this type
//! has no field it could be put in.
//!
//! A key the daemon does not send reads as its default, and a word this build does not know is
//! kept as [`GatewayAuth::Unknown`] rather than guessed at: the tolerant reader of
//! `docs/control-api.md`.

use super::error::DesktopError;
use crate::protocol::dashboard::is_unchanged_marker;
use crate::protocol::gpu::BoardMemory;
use crate::protocol::status::{ProcessState, StatusDto, TransitionState};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// `GET /gateway`, as the shell reads it: the port, its mode, and no token in any shape.
///
/// The keys are the daemon's own (`lan_exposed`, not `lanExposed`): the webview's schema reads the
/// route's shape, and a key it cannot find reads as `false`, which for the network flag would say
/// "this machine only" about a port that is open to the network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GatewayInfo {
    /// The port is bound.
    pub listening: bool,
    /// The address it is bound to.
    pub address: String,
    /// The port.
    pub port: u16,
    /// How the port guards itself.
    pub auth: GatewayAuth,
    /// The bind reaches the network, not only this machine.
    pub lan_exposed: bool,
}

/// How the public inference port guards itself, as `GET /gateway` names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GatewayAuth {
    /// A bearer token from the OS keyring guards the port.
    #[default]
    Token,
    /// No token: the port serves the loopback only.
    Off,
    /// A word this build does not know, read as what it is: no assumption about the mode.
    Unknown,
}

impl GatewayAuth {
    /// The mode of a word on the wire.
    fn of(word: &str) -> Self {
        match word {
            "token" => Self::Token,
            "off" => Self::Off,
            _ => Self::Unknown,
        }
    }

    /// The word on the wire.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Token => "token",
            Self::Off => "off",
            Self::Unknown => "unknown",
        }
    }
}

impl std::fmt::Display for GatewayAuth {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::str::FromStr for GatewayAuth {
    type Err = crate::desktop::prefs::WordError;

    fn from_str(word: &str) -> Result<Self, Self::Err> {
        Ok(Self::of(word))
    }
}

/// The body of `GET /gateway` as a client reads it: every key optional, so a daemon of another
/// build answers and the keys this one knows are used.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct GatewayReply {
    listening: bool,
    address: String,
    port: u16,
    auth: String,
    lan_exposed: bool,
}

impl From<GatewayReply> for GatewayInfo {
    fn from(reply: GatewayReply) -> Self {
        Self {
            listening: reply.listening,
            address: reply.address,
            port: reply.port,
            auth: GatewayAuth::of(&reply.auth),
            lan_exposed: reply.lan_exposed,
        }
    }
}

/// What the window knows, from its own read of the dashboard, about a model that serves: the
/// question the window's version probe is held back on (`locate_runtime`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServingState {
    /// A model process exists, or a start, switch or stop is in flight.
    Serving,
    /// The newest dashboard says no model runs and nothing is in flight.
    NotServing,
    /// The window cannot tell: no dashboard yet, or the document has no readable status.
    Unknown,
}

impl ServingState {
    /// Whether the version probe is held back: it runs only on the affirmative "no model runs",
    /// and never while the answer is unknown.
    pub(crate) fn holds_probe(self) -> bool {
        self != Self::NotServing
    }

    /// What the newest dashboard `view` says, if there is one yet: none yet is unknown.
    pub(crate) fn from_view(view: Option<&DashboardView>) -> Self {
        view.map_or(Self::Unknown, DashboardView::serving_state)
    }
}

/// The dashboard as the shell reads it: the document the daemon served, with an unchanged model
/// list merged back in, so every event carries the whole list.
///
/// The components that have a type of their own (`status`) are decoded from it where Rust needs
/// them; the rest go to the webview as the JSON they are. A component the daemon does not send is
/// missing, not null, and a word this build does not know reads as its default.
#[derive(Clone, Debug)]
pub struct DashboardView {
    document: Value,
    /// The `status` component, decoded when the view was made: every reader of it (the pace, the
    /// ownership note, the notices, the tray, the guards of a stop) shares this one decode.
    status: Option<StatusDto>,
    /// A hash of the daemon's answer, for an answer that states its own time.
    digest: Option<u64>,
}

/// Two views are the same when their documents are: the status and the digest are read from them.
impl PartialEq for DashboardView {
    fn eq(&self, other: &Self) -> bool {
        self.document == other.document
    }
}

/// A view is its document on the wire: the webview's schema reads the document, not a wrapper.
impl Serialize for DashboardView {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.document.serialize(serializer)
    }
}

/// The key of the model list in the document.
const MODELS: &str = "models";

/// The hash of the text of one answer.
fn digest_of(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl DashboardView {
    /// A view over `document`, whose answer `digest` hashes (worked out only when it is kept). The
    /// digest is kept only for a document that states its own time (`sampled_at_ms`): a page
    /// that counts from the document's clock then gets a new document whenever the clock moves,
    /// and a document with no clock is one the page has to be sent again to see time pass.
    fn made_of(document: Value, digest: impl FnOnce() -> u64) -> Self {
        let status = document
            .get("status")
            .and_then(|part| StatusDto::deserialize(part).ok());
        let timed = document.get("sampled_at_ms").is_some_and(Value::is_u64);
        Self {
            status,
            digest: timed.then(digest),
            document,
        }
    }

    /// The document of one answer. A body that is not a JSON object is a failed poll; the poller
    /// keeps the view it had, and says so.
    pub(crate) fn from_body(body: &str) -> Result<Self, DesktopError> {
        let document: Value =
            serde_json::from_str(body).map_err(|source| DesktopError::Control {
                path: "/dashboard".to_owned(),
                source: DesktopError::cause(source),
            })?;
        if !document.is_object() {
            return Err(DesktopError::Control {
                path: "/dashboard".to_owned(),
                source: DesktopError::words("the answer is not a document"),
            });
        }
        Ok(Self::made_of(document, || digest_of(body)))
    }

    /// The answer of one poll, as a document. A value that is not a JSON object is a failed poll,
    /// the same answer [`from_body`](Self::from_body) gives for a body that is not one. A shell
    /// hands this its own fixture, so the type it passes on is the type it reads.
    pub fn from_json(document: &Value) -> Result<Self, DesktopError> {
        if !document.is_object() {
            return Err(DesktopError::Control {
                path: "/dashboard".to_owned(),
                source: DesktopError::words("the answer is not a document"),
            });
        }
        Ok(Self::made_of(document.clone(), || {
            digest_of(&document.to_string())
        }))
    }

    /// The answer of one poll, with the model list the window already holds put back where the
    /// daemon wrote `{"unchanged": true}`. `None` when the marker came and there is no list to put
    /// back — the poll named a revision this side does not hold — so the caller asks again for the
    /// whole list instead of publishing a marker as if it were one. The digest stays the
    /// answer's own: a list put back is the list the answer's `models_revision` names.
    pub(crate) fn merged_with(self, previous: Option<&Self>) -> Option<Self> {
        let Some(models) = self.document.get(MODELS) else {
            return Some(self);
        };
        if !is_unchanged_marker(models) {
            return Some(self);
        }
        let held = previous
            .and_then(|previous| previous.document.get(MODELS))
            .filter(|models| !is_unchanged_marker(models))
            .cloned()?;
        let mut document = self.document;
        if let Some(object) = document.as_object_mut() {
            object.insert(MODELS.to_owned(), held);
        }
        Some(Self { document, ..self })
    }

    /// The whole document, as the webview reads it: what a dashboard event carries, by reference.
    pub fn document(&self) -> &Value {
        &self.document
    }

    /// The document without its model list: what a page that holds the list of this view's
    /// `models_revision` is sent. Every other part is copied, which is the few KB the list is not:
    /// the list itself is never copied.
    pub fn document_without_models(&self) -> Value {
        match self.document.as_object() {
            Some(object) => Value::Object(
                object
                    .iter()
                    .filter(|(name, _)| name.as_str() != MODELS)
                    .map(|(name, part)| (name.clone(), part.clone()))
                    .collect(),
            ),
            None => self.document.clone(),
        }
    }

    /// A hash of the daemon's answer this view was made of. Two views with the same digest are the
    /// same document, and a shell that sent one need not send the other. `None` for a document
    /// that states no time of its own, which is always sent.
    pub fn digest(&self) -> Option<u64> {
        self.digest
    }

    /// One component of the dashboard, as the daemon wrote it.
    pub fn component(&self, name: &str) -> Option<Value> {
        self.document.get(name).cloned()
    }

    /// One component of the dashboard by reference, for a reader that decodes it and keeps nothing
    /// of the document: the model list is most of the document, and a copy of it per read is what
    /// this saves.
    pub(crate) fn part(&self, name: &str) -> Option<&Value> {
        self.document.get(name)
    }

    /// The card of the `gpu` component and what the daemon attributed to the model on it; all
    /// `None` for a component that is not a board.
    pub(crate) fn gpu_memory(&self) -> BoardMemory {
        // best effort: a component that is not a board names no figure.
        self.document
            .get("gpu")
            .and_then(|gpu| BoardMemory::deserialize(gpu).ok())
            .unwrap_or_default()
    }

    /// The names of the components this view carries.
    pub fn components(&self) -> Vec<String> {
        self.document
            .as_object()
            .map(|object| object.keys().map(String::from).collect())
            .unwrap_or_default()
    }

    /// The revision of the model list this view answers with.
    pub fn models_revision(&self) -> Option<u64> {
        self.document.get("models_revision").and_then(Value::as_u64)
    }

    /// The daemon's own counter of published snapshots.
    pub fn revision(&self) -> Option<u64> {
        self.document.get("revision").and_then(Value::as_u64)
    }

    /// What this document says a model that serves is in: `Unknown` when the document has no
    /// readable status.
    pub(crate) fn serving_state(&self) -> ServingState {
        match self.status() {
            Some(status) if status.state == ProcessState::Running || status.is_loading() => {
                ServingState::Serving
            }
            Some(_) => ServingState::NotServing,
            None => ServingState::Unknown,
        }
    }

    /// The status of the daemon, decoded once when the view was made: the type Rust reads, beside
    /// the JSON the webview reads.
    pub(crate) fn status(&self) -> Option<&StatusDto> {
        self.status.as_ref()
    }

    /// The numbers on screen move: a request is being answered on the public port, or the daemon
    /// is in a lifecycle transition. Only then is the fast pace worth it.
    pub(crate) fn in_flight(&self) -> bool {
        self.status().is_some_and(|status| {
            status.request_telemetry.gateway.in_flight > 0
                || status
                    .transition
                    .as_ref()
                    .is_some_and(|transition| transition.state == TransitionState::Running)
        })
    }
}
