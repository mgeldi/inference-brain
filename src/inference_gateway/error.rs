//! Why the gateway answered a request with an error, and why a public listener could not be
//! bound. The `Display` text of every variant is the message the gateway reported before these
//! types existed: the first is the `message` of the JSON error a client reads, the second
//! reaches the control API and the event log.

use crate::control_error::Cause;
use crate::hibernation::AdmissionError;
use crate::protocol::gateway::GatewayCode;
use crate::units::Port;
use std::io;

/// Why a request ended without being proxied, and the status the client gets for it.
#[derive(Debug, thiserror::Error)]
pub(crate) enum GatewayError {
    // ---- what the lifecycle host answers with
    /// 409: the host refused while the request's generation still held lifecycle authority.
    #[error(transparent)]
    Conflict(Cause),
    /// 503: the host is gone, or the lifecycle moved on under the request.
    #[error(transparent)]
    Unavailable(Cause),
    /// 500: the host's worker did not finish.
    #[error(transparent)]
    Internal(Cause),
    /// 503: the host was dropped, so the daemon is stopping.
    #[error("daemon stopped")]
    HostStopped,
    /// 503: the request's lifecycle generation ended before its context was prepared.
    #[error("lifecycle authority changed before context preparation")]
    StaleAuthority,

    // ---- what the gateway refuses itself
    /// 409: loading and unloading belong to the control socket.
    #[error("model lifecycle is owned by the Inference Brain control socket")]
    LifecycleOwned,
    /// 503: a slot mutation needs a backend that is already loaded.
    #[error("native slot mutation requires an already loaded backend")]
    SlotMutationNeedsLoaded,
    /// 503: admission refused the request or cancelled its wait.
    #[error(transparent)]
    Admission(#[from] AdmissionError),
    /// 408: the body upload stalled, or took longer than the gateway waits.
    #[error("request body upload timed out")]
    UploadTimedOut,
    /// 413: the body is over the limit, as its `Content-Length` declares or as it arrives.
    #[error("request body exceeds {}", crate::human::bytes(*.limit))]
    BodyTooLarge { limit: u64 },
    /// 503: the bodies being held already take all the gateway may hold; this one is not read.
    #[error("the gateway is holding as many request bodies as it may; try again shortly")]
    BodyBufferFull,
    /// 503: the client's address already holds all of the bodies it may; this one is not read.
    #[error("this address is holding as many request bodies as it may; try again shortly")]
    BodyShareFull,
    /// 503 with `Retry-After: 1`: the slot ledger of this endpoint runs all the slots the launch
    /// states (or the gateway's quota for a pool), and its line has no place left for this request
    /// (R-9). The number is the capacity the port named in its own row of the event log —
    /// never a client's text — and a slot is soon free, which is the whole of the hint.
    #[error("this port runs {slots} requests at once, and its line is full; try again shortly")]
    SlotsFull { slots: usize },
    /// 400: the client is still there but its body is not a body, such as a broken chunk.
    #[error("request body could not be read: {0}")]
    BodyUnreadable(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// 499: the client closed the connection before it had sent its body. The status is what the
    /// event log would say; nobody is left to receive it, so the gateway sends no answer at all.
    #[error("the client closed the connection during the upload")]
    ClientDisconnected,
    /// 400: the conversation ID header is not text.
    #[error("invalid conversation ID header")]
    InvalidConversationHeader,
    /// 400: the request target cannot be forwarded.
    #[error(transparent)]
    InvalidTarget(#[from] hyper::http::uri::InvalidUri),
    /// 504: the request waited for its turn or for readiness longer than the gateway allows.
    #[error("request queue/readiness wait timed out")]
    QueueTimedOut,

    // ---- who may ask, and how often
    /// 401 `not_authorised`: the request carries no bearer token, or not this port's (R-8).
    /// Checked after the head and before the body is read; the answer carries
    /// `WWW-Authenticate: Bearer`, which `reply` adds. The words are the gateway's own: a
    /// refusal never prints a token, the client's or its own.
    #[error("this port demands a bearer token; the request presented none it accepts")]
    NotAuthorised,
    /// 403 `host_forbidden`: the `Host` names no address of this port, or the `Origin` of a
    /// browser does. Neither the refused name nor the bound address is echoed:
    /// the words are the gateway's own.
    #[error("the Host or Origin of this request names no address of this port")]
    HostForbidden,
    /// 503 `switch_rate_limited` with a `Retry-After` of `secs`: the routed
    /// switches of this gateway have used up `[settings].gateway_switch_max_per_minute`. The
    /// numbers are the catalog's and the window's, never client text; the request started nothing
    /// and fenced nothing, and `secs` is the whole seconds the oldest place in the window still
    /// needs, rounded up.
    #[error(
        "this port starts {max} model switches at most per minute; this one is beyond them, ask again in {secs} s"
    )]
    SwitchRateLimited { max: u64, secs: u32 },
    /// 503 `gateway_token_unavailable`: the port is in token mode and the daemon holds no token
    /// to compare against, because the OS keyring could not be read or refused the store of a
    /// first start. Nothing is generated and nothing is kept in memory, so every
    /// request of this port is answered the same way until the keyring works: the words name the
    /// keyring and the remedy, and they carry **no** token text and **no** `Retry-After` — no
    /// asking again cures a locked keyring, the operator does.
    #[error(
        "this port has no bearer token to answer with: the OS keyring gave the daemon none; the operator can read the keyring, or set `[settings].gateway_auth = \"off\"` for a loopback bind"
    )]
    GatewayTokenUnavailable,

    // ---- what the routing of a request answers with
    /// 404: the name in the request's `model` is not a key, an alias or a served id of the
    /// catalog this port publishes. The answer carries the list of the models a client can name.
    /// The name is the client's own text, cut to the length a refusal echoes.
    #[error("{name} is not a model this port serves; the list it has is in this answer")]
    ModelNotFound { name: String },
    /// 409: the name is a routable model of the catalog, and this port answers for another one —
    /// the model that is loaded, or the one it would wake, or none of them while the daemon runs
    /// and wakes nothing. Only a port with `[settings].gateway_routing = "fixed"` answers with it:
    /// by default a routable name the port does not answer for is the switch
    /// (`Self::ModelSwitching`), which replaced this refusal, and the word stays because a
    /// code is a word a client acts on and is never renamed.
    #[error("{}", model_not_served(.name, .served.as_ref()))]
    ModelNotServed {
        name: String,
        served: Option<String>,
    },
    /// 503 with `Retry-After: 30`: the port is switching to the model a routed request asked for,
    /// and the switch did not start inside its bound — a stream is running, and the fence will not
    /// cut it. The name is the catalog's key, never the client's text, so the words need no
    /// [`routing::ECHO_MAX`] cut: a client cannot put anything in them.
    #[error("this port is switching to {model}; ask again in a moment")]
    ModelSwitching { model: String },
    /// 503 with `Retry-After` of `secs`: the switch to this model failed a moment ago and the
    /// port refuses it for the window. The name is the catalog's key; the words are the
    /// gateway's own and carry nothing of the failure.
    #[error("this port failed to start {model} recently; ask again in {secs} s")]
    SwitchBackoff { model: String, secs: u32 },
    /// 503 with `Retry-After` of `secs`: the model that is loaded became ready less than the
    /// dwell ago and is not idle, and the port will not switch it away. The name is the
    /// catalog's key; the words are the gateway's own.
    #[error("this port will not switch to {model} for another {secs} s")]
    SwitchDwell { model: String, secs: u32 },
    /// 503 `model_unavailable`: the switch's host refused, and every request that joined the
    /// one attempt reads this shared answer. The status, the word and the sentence are
    /// the struct's — a generic sentence naming the model, never the host's paths, programs or
    /// sentences: the cause of the refusal goes to the event log.
    #[error("{}", .0.message)]
    SwitchRefused(std::sync::Arc<crate::protocol::routing::SwitchRefusal>),
    /// 503 `model_unavailable`: the host could not start the model a routed request named, for a
    /// reason whose text belongs to the daemon's log and not to the public port. The
    /// client's sentence names the model — the catalog's key, never client text — and says where
    /// the why is; `detail()` carries the cause.
    #[error("this port could not start {model}; the daemon's log says why")]
    SwitchFailed { model: String, cause: String },
    /// 503 `model_unavailable`, in the **same words and the same code** as
    /// [`Self::SwitchFailed`] (the client learns nothing new): the host refused because a
    /// credential the launch names could not be read. It is a variant of its own because of
    /// **where** it is said — outside the lifecycle lock, before the fence's first stop (N-m2) —
    /// which is the fact the switch window reads: the attempt started no switch, so its place
    /// goes back. `detail()` carries the keyring's sentence.
    #[error("this port could not start {model}; the daemon's log says why")]
    CredentialRefused { model: String, cause: String },
    /// 409 `conflict`: the catalog row the request named cannot be started as asked — a control
    /// 4xx the host answered before it launched, so a client retrying the request gains
    /// nothing. The client's sentence says the row is not startable; `detail()` carries the
    /// control text for the log.
    #[error(
        "this port cannot start {model}; the catalog row is not startable, the daemon's log says why"
    )]
    SwitchRejected { model: String, cause: String },
    /// 409 `mode_not_applied`: the request named a **role**, and the model it names cannot be
    /// launched in the mode the role asks for (R-7). The name routes and the mode does not, so this
    /// is the request's own ask and no state of the launch: asking again buys nothing, and the port
    /// fences, stops and starts nothing for it. The client's sentence names the catalog's key and
    /// the catalog's mode word — never the client's text — and `detail()` carries the mode check's
    /// own sentence for the daemon's log.
    #[error(
        "this port cannot run {model} in the mode {mode}; the model applies no mode of that name"
    )]
    ModeNotApplied {
        model: String,
        mode: String,
        cause: String,
    },
    /// 503: the switch ran, the model the request named did not start, and the fallback is
    /// serving this port. The words name the two facts the client needs — the model asked for
    /// and the model that runs now — and **not the failure's cause**: the
    /// cause is a launch text with paths, and it goes to the event log through `detail()`. Its
    /// code is the launch's own word for a model that is not there, and no time to wait is
    /// named: a fallback is not a state a request cures by asking again.
    #[error("{model} did not start; this port answers for the fallback {serving}")]
    SwitchFellBack {
        model: String,
        cause: String,
        serving: String,
    },
    /// 400: the body names a model more than once at its top level. The port will not choose
    /// between them: its rewrite and the backend's read of the body would land on different ones.
    #[error("the request body names a model more than once; name one model")]
    DuplicateModelKey,
    /// 400: the top level of the body could not be read, so the gateway has no name to route and
    /// no `stream` to answer by. It does not fall back to the model it happens to have.
    #[error("the request body is not a JSON object this port can read")]
    MalformedBody,
    /// 400 `invalid_request`: a chat completion whose `messages` are missing, empty, not a list or
    /// hold a message without a known role; an engine would answer it with invented text.
    #[error("{0}")]
    InvalidMessages(&'static str),
    /// 400 `vision_unavailable`: the request carries a picture, and the model it is routed to
    /// reads none. The name is the catalog's key, never the client's text.
    #[error("{}", no_vision(.model, *.why))]
    VisionUnavailable { model: String, why: NoVision },
    /// 502: the answer of a routed request names a model other than the one the gateway routed it
    /// to, so what served it is not what the client was told it would.
    #[error("the backend answered as {answered}, not the routed model {routed}")]
    IdentityMismatch { answered: String, routed: String },

    // ---- the backend behind the gateway
    /// 502: the task that forwards the request ended without an answer.
    #[error("upstream worker stopped")]
    UpstreamStopped,
    /// 502
    #[error("backend connection: {0}")]
    BackendConnect(#[source] io::Error),
    /// 502
    #[error(transparent)]
    BackendHandshake(hyper::Error),
    /// 502: the lifecycle moved on before the request reached the backend.
    #[error("request cancelled before backend dispatch")]
    CancelledBeforeDispatch,
    /// 502: the backend ended the connection, or reset it, after the request was sent and before
    /// it answered.
    #[error("the backend closed the connection")]
    BackendClosed,
    /// 502: the request to the backend failed for any other reason.
    #[error("backend request failed: {0}")]
    BackendRequest(hyper::Error),
}

/// Why a model reads no picture, which says what a client can do about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoVision {
    /// The engine can read pictures and this launch runs without its picture reader: the window
    /// switches it on.
    Off,
    /// The engine reads no pictures.
    Cannot,
}

/// The sentence of the 400 for a picture sent to a model that reads none. It names the catalog's
/// key, the window's own label for the switch, and what to send instead.
fn no_vision(model: &str, why: NoVision) -> String {
    match why {
        NoVision::Off => format!(
            "{model} runs with images off, so it cannot read the image in this request. Switch on \"Understand images (Vision)\" on the model's page in Inference Brain, or send the request without the image."
        ),
        NoVision::Cannot => format!(
            "{model} does not read images. Send the request without the image, or use a model whose entry in GET /v1/models says \"vision\": true."
        ),
    }
}

/// The sentence of the 409 for a name the catalog has: the model this port answers for when it
/// answers for one — the model that is loaded, or the one the launch gate would wake — and the
/// plain state of a port that answers for none, with nothing loaded and nothing to wake.
fn model_not_served(name: &str, served: Option<&String>) -> String {
    match served {
        Some(key) => {
            format!("{name} is a model of this catalog, and this port answers requests for {key}")
        }
        None => format!(
            "{name} is a model of this catalog, and this port has no model loaded to answer for it"
        ),
    }
}

impl GatewayError {
    /// The HTTP status of the answer for this failure.
    pub(crate) fn status(&self) -> u16 {
        match self {
            Self::Conflict(_)
            | Self::LifecycleOwned
            | Self::ModelNotServed { .. }
            | Self::SwitchRejected { .. }
            | Self::ModeNotApplied { .. } => 409,
            Self::ModelNotFound { .. } => 404,
            Self::NotAuthorised => 401,
            Self::HostForbidden => 403,
            Self::Unavailable(_)
            | Self::HostStopped
            | Self::StaleAuthority
            | Self::SlotMutationNeedsLoaded
            | Self::GatewayTokenUnavailable
            | Self::SwitchRateLimited { .. }
            | Self::BodyBufferFull
            | Self::BodyShareFull
            | Self::SlotsFull { .. }
            | Self::ModelSwitching { .. }
            | Self::SwitchBackoff { .. }
            | Self::SwitchDwell { .. }
            | Self::SwitchFailed { .. }
            | Self::CredentialRefused { .. }
            | Self::SwitchFellBack { .. }
            | Self::Admission(_) => 503,
            Self::SwitchRefused(refusal) => refusal.status,
            Self::Internal(_) => 500,
            Self::UploadTimedOut => 408,
            Self::BodyTooLarge { .. } => 413,
            Self::BodyUnreadable(_)
            | Self::InvalidConversationHeader
            | Self::InvalidTarget(_)
            | Self::DuplicateModelKey
            | Self::MalformedBody
            | Self::InvalidMessages(_)
            | Self::VisionUnavailable { .. } => 400,
            Self::ClientDisconnected => 499,
            Self::QueueTimedOut => 504,
            Self::UpstreamStopped
            | Self::BackendConnect(_)
            | Self::BackendHandshake(_)
            | Self::CancelledBeforeDispatch
            | Self::BackendClosed
            | Self::BackendRequest(_)
            | Self::IdentityMismatch { .. } => 502,
        }
    }

    /// The machine-readable `code` of the answer for this failure: the word a client of
    /// the public port acts on, beside the `message` it reads. A refusal whose cause is a state of
    /// the launch is named by [`crate::inference_gateway::reply`], which is where the state is
    /// read; this is the word for the failure itself.
    pub(crate) fn code(&self) -> GatewayCode {
        match self {
            Self::ModelNotFound { .. } => GatewayCode::ModelNotFound,
            Self::ModelNotServed { .. } => GatewayCode::ModelNotServed,
            Self::ModelSwitching { .. } => GatewayCode::ModelSwitching,
            Self::SwitchBackoff { .. } => GatewayCode::SwitchBackoff,
            Self::SwitchDwell { .. } => GatewayCode::SwitchDwell,
            Self::SwitchFailed { .. } => GatewayCode::ModelUnavailable,
            Self::CredentialRefused { .. } => GatewayCode::ModelUnavailable,
            Self::SwitchRejected { .. } => GatewayCode::Conflict,
            Self::ModeNotApplied { .. } => GatewayCode::ModeNotApplied,
            Self::SwitchRefused(refusal) => refusal.code,
            Self::SwitchFellBack { .. } => GatewayCode::ModelUnavailable,
            Self::DuplicateModelKey => GatewayCode::DuplicateModelKey,
            Self::MalformedBody => GatewayCode::MalformedJson,
            Self::InvalidMessages(_) => GatewayCode::InvalidRequest,
            Self::VisionUnavailable { .. } => GatewayCode::VisionUnavailable,
            Self::IdentityMismatch { .. } => GatewayCode::IdentityMismatch,
            Self::Conflict(_) => GatewayCode::Conflict,
            Self::Unavailable(_) => GatewayCode::Unavailable,
            Self::Internal(_) => GatewayCode::Internal,
            Self::HostStopped => GatewayCode::DaemonStopped,
            Self::StaleAuthority => GatewayCode::StaleAuthority,
            Self::LifecycleOwned => GatewayCode::LifecycleOwned,
            Self::SlotMutationNeedsLoaded => GatewayCode::SlotMutationNeedsLoaded,
            Self::Admission(AdmissionError::LoadingPaused) => GatewayCode::ModelLoadingPaused,
            Self::Admission(_) => GatewayCode::ModelNotLoaded,
            Self::NotAuthorised => GatewayCode::NotAuthorised,
            Self::HostForbidden => GatewayCode::HostForbidden,
            Self::GatewayTokenUnavailable => GatewayCode::GatewayTokenUnavailable,
            Self::SwitchRateLimited { .. } => GatewayCode::SwitchRateLimited,
            Self::UploadTimedOut => GatewayCode::UploadTimedOut,
            Self::BodyTooLarge { .. } => GatewayCode::BodyTooLarge,
            Self::BodyBufferFull => GatewayCode::BodyBufferFull,
            Self::BodyShareFull => GatewayCode::BodyShareFull,
            Self::SlotsFull { .. } => GatewayCode::SlotsFull,
            Self::BodyUnreadable(_) => GatewayCode::BodyUnreadable,
            Self::ClientDisconnected => GatewayCode::ClientDisconnected,
            Self::InvalidConversationHeader => GatewayCode::InvalidConversationHeader,
            Self::InvalidTarget(_) => GatewayCode::InvalidTarget,
            Self::QueueTimedOut => GatewayCode::QueueTimeout,
            Self::UpstreamStopped => GatewayCode::UpstreamStopped,
            Self::BackendConnect(_) => GatewayCode::BackendConnect,
            Self::BackendHandshake(_) => GatewayCode::BackendHandshake,
            Self::CancelledBeforeDispatch => GatewayCode::CancelledBeforeDispatch,
            Self::BackendClosed => GatewayCode::BackendClosed,
            Self::BackendRequest(_) => GatewayCode::BackendRequest,
        }
    }

    /// The text for the daemon's event log, and for it alone: the host's cause behind a
    /// switch refusal, in full. `error_reply` never reads this door — a routed switch's
    /// refusal names the model on the wire and the paths, programs and sentences of the
    /// failure go here. `None` is a failure with nothing behind it.
    pub(crate) fn detail(&self) -> Option<String> {
        match self {
            Self::SwitchFailed { cause, .. }
            | Self::CredentialRefused { cause, .. }
            | Self::SwitchRejected { cause, .. }
            | Self::ModeNotApplied { cause, .. } => Some(cause.clone()),
            Self::SwitchFellBack {
                model,
                cause,
                serving,
                ..
            } => Some(format!(
                "{model} did not start: {cause}; the fallback {serving} is running"
            )),
            Self::Conflict(cause) | Self::Unavailable(cause) | Self::Internal(cause) => {
                Some(cause.to_string())
            }
            _ => None,
        }
    }

    /// The failure of a request sent to the backend, told apart: a connection the backend ended
    /// or reset is [`Self::BackendClosed`], whatever hyper calls it.
    pub(super) fn backend_request(error: hyper::Error) -> Self {
        if is_disconnect(&error) || error.is_closed() || error.is_canceled() {
            Self::BackendClosed
        } else {
            Self::BackendRequest(error)
        }
    }
}

/// Whether `error`, or a cause of it, says the other end of a connection ended it: it closed
/// the connection in the middle of a message, or reset it.
pub(super) fn is_disconnect(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut next = Some(error);
    while let Some(error) = next {
        if let Some(error) = error.downcast_ref::<hyper::Error>()
            && error.is_incomplete_message()
        {
            return true;
        }
        if let Some(error) = error.downcast_ref::<io::Error>()
            && matches!(
                error.kind(),
                io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::BrokenPipe
            )
        {
            return true;
        }
        next = error.source();
    }
    false
}

/// The client is gone: the service returns this instead of an answer, and hyper drops the
/// connection without writing anything.
#[derive(Debug, thiserror::Error)]
#[error("the client closed the connection")]
pub(super) struct ClientGone;

/// The words of a public port that another program holds: the port, and both ways to move it —
/// the window's setting and the catalog key a daemon run by hand reads — or to free it. Never the
/// operating system's own line, which is in the system's language.
fn port_in_use_words(host: &str, public: Port) -> String {
    format!(
        "public inference port {host}:{public} is already used by another program on this PC: choose another port in the settings (Expert, Gateway) or with `default_port` under `[settings]` of the catalog, or close the program that uses it"
    )
}

impl ListenError {
    /// The refusal of a failed bind of `host:public`: [`ListenError::PortInUse`] when another
    /// program holds the port, else the OS's own sentence ([`ListenError::Bind`]).
    pub(crate) fn bind(host: &str, public: Port, source: io::Error) -> Self {
        if source.kind() == io::ErrorKind::AddrInUse {
            return Self::PortInUse {
                host: host.to_owned(),
                public,
            };
        }
        Self::Bind {
            host: host.to_owned(),
            public,
            source,
        }
    }
}

/// Why a public inference listener could not be made to serve.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ListenError {
    #[error("public inference port must be nonzero")]
    PublicPortZero,
    #[error("gateway runtime: {0}")]
    Runtime(#[source] io::Error),
    #[error("private backend port collides with a public endpoint")]
    PortCollision,
    /// The bind reaches beyond the loopback and the port has no token to guard it with:
    /// `[settings].gateway_auth = off` is honoured for a loopback bind, and the bind is
    /// published nowhere (LAN exposure is explicit). The refusal names the key, so the
    /// load says where to change it; the display of `host` is the catalog's own address, which
    /// is a published fact, not a secret.
    #[error(
        "public inference bind to {host} is not published: `[settings].gateway_auth = off` is honoured for a loopback bind only, and a port that reaches the world demands a token"
    )]
    NotPublished { host: String },
    #[error("resolve public inference host: {0}")]
    ResolveHost(#[source] io::Error),
    #[error("public inference host resolves to no address")]
    NoAddress,
    /// Another program holds the port: the one wording of that fact, which the
    /// daemon's exit message, the event and the refusal carry ([`port_in_use_words`]); the window
    /// words it again in its own language from the `port_in_use` code of the refusal. Made by
    /// [`ListenError::bind`] from the bind's `AddrInUse`.
    #[error("{}", port_in_use_words(.host, *.public))]
    PortInUse { host: String, public: Port },
    #[error("bind public inference {host}:{public}: {source}")]
    Bind {
        host: String,
        public: Port,
        #[source]
        source: io::Error,
    },
    #[error("gateway nonblocking: {0}")]
    NonBlocking(#[source] io::Error),
    #[error(transparent)]
    Register(io::Error),
    /// Binding the new listener failed, and so did putting the previous one back.
    #[error("{error}; previous public listener restoration failed: {restore}")]
    RestoreFailed {
        error: Box<ListenError>,
        restore: Box<ListenError>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_and_status_are_unchanged() {
        let io = || io::Error::other("denied");
        let invalid_target = "not a target\n".parse::<hyper::Uri>().unwrap_err();
        let invalid_target_text = invalid_target.to_string();
        let cases: Vec<(GatewayError, u16, String)> = vec![
            (
                GatewayError::Conflict(Cause::message("busy")),
                409,
                "busy".into(),
            ),
            (
                GatewayError::Unavailable(Cause::message("moved on")),
                503,
                "moved on".into(),
            ),
            (
                GatewayError::Internal(Cause::message("worker lost")),
                500,
                "worker lost".into(),
            ),
            (GatewayError::HostStopped, 503, "daemon stopped".into()),
            (
                GatewayError::StaleAuthority,
                503,
                "lifecycle authority changed before context preparation".into(),
            ),
            (
                GatewayError::LifecycleOwned,
                409,
                "model lifecycle is owned by the Inference Brain control socket".into(),
            ),
            (
                GatewayError::SlotMutationNeedsLoaded,
                503,
                "native slot mutation requires an already loaded backend".into(),
            ),
            (
                GatewayError::Admission(AdmissionError::Stopped),
                503,
                "model is explicitly stopped".into(),
            ),
            (
                GatewayError::UploadTimedOut,
                408,
                "request body upload timed out".into(),
            ),
            (
                GatewayError::BodyTooLarge {
                    limit: 256 * 1024 * 1024,
                },
                413,
                "request body exceeds 256.0 MiB".into(),
            ),
            (
                GatewayError::BodyTooLarge { limit: 64 },
                413,
                "request body exceeds 64.0 B".into(),
            ),
            (
                GatewayError::BodyBufferFull,
                503,
                "the gateway is holding as many request bodies as it may; try again shortly".into(),
            ),
            (
                GatewayError::BodyShareFull,
                503,
                "this address is holding as many request bodies as it may; try again shortly"
                    .into(),
            ),
            (
                GatewayError::BodyUnreadable(Box::new(io())),
                400,
                "request body could not be read: denied".into(),
            ),
            (
                GatewayError::ClientDisconnected,
                499,
                "the client closed the connection during the upload".into(),
            ),
            (
                GatewayError::InvalidConversationHeader,
                400,
                "invalid conversation ID header".into(),
            ),
            (
                GatewayError::InvalidTarget(invalid_target),
                400,
                invalid_target_text,
            ),
            (
                GatewayError::QueueTimedOut,
                504,
                "request queue/readiness wait timed out".into(),
            ),
            (
                GatewayError::UpstreamStopped,
                502,
                "upstream worker stopped".into(),
            ),
            (
                GatewayError::BackendConnect(io()),
                502,
                "backend connection: denied".into(),
            ),
            (
                GatewayError::CancelledBeforeDispatch,
                502,
                "request cancelled before backend dispatch".into(),
            ),
            (
                GatewayError::BackendClosed,
                502,
                "the backend closed the connection".into(),
            ),
            (
                GatewayError::ModelNotFound {
                    name: "gamma".into(),
                },
                404,
                "gamma is not a model this port serves; the list it has is in this answer".into(),
            ),
            (
                GatewayError::ModelNotServed {
                    name: "beta".into(),
                    served: Some("alpha".into()),
                },
                409,
                "beta is a model of this catalog, and this port answers requests for alpha".into(),
            ),
            (
                GatewayError::ModelNotServed {
                    name: "beta".into(),
                    served: None,
                },
                409,
                "beta is a model of this catalog, and this port has no model loaded to answer for it"
                    .into(),
            ),
            (
                GatewayError::ModelSwitching {
                    model: "beta".into(),
                },
                503,
                "this port is switching to beta; ask again in a moment".into(),
            ),
            (
                // The shared refusal's `detail()` is `None`: the wire carries the struct's
                // sentence, and the cause stayed in the log where the attempt wrote it.
                GatewayError::SwitchRefused(std::sync::Arc::new(
                    crate::protocol::routing::SwitchRefusal {
                        status: 503,
                        code: GatewayCode::ModelUnavailable,
                        message: "this port could not start beta; the daemon's log says why".into(),
                        retry_after: None,
                    },
                )),
                503,
                "this port could not start beta; the daemon's log says why".into(),
            ),
            (
                // The client's sentence names the model and the fallback and
                // not the cause — `detail()` carries it, to the event log.
                GatewayError::SwitchFellBack {
                    model: "beta".into(),
                    cause: "the spawn failed: /synthetic/dir/program".into(),
                    serving: "alpha".into(),
                },
                503,
                "beta did not start; this port answers for the fallback alpha".into(),
            ),
            (
                GatewayError::SwitchFailed {
                    model: "beta".into(),
                    cause: "backend executable missing: /synthetic/dir/program".into(),
                },
                503,
                "this port could not start beta; the daemon's log says why".into(),
            ),
            (
                // N-m2: the credential refusal is the host's generic 503 words, in the client's
                // ears: the keyring's sentence goes to the log, and the place rule reads the
                // variant, not the wire.
                GatewayError::CredentialRefused {
                    model: "beta".into(),
                    cause: "the Secret Service keyring could not be asked".into(),
                },
                503,
                "this port could not start beta; the daemon's log says why".into(),
            ),
            (
                GatewayError::SwitchRejected {
                    model: "beta".into(),
                    cause: "model beta is not in the catalog".into(),
                },
                409,
                "this port cannot start beta; the catalog row is not startable, the daemon's log says why".into(),
            ),
            (
                GatewayError::SwitchDwell {
                    model: "beta".into(),
                    secs: 12,
                },
                503,
                "this port will not switch to beta for another 12 s".into(),
            ),
            (
                GatewayError::SwitchBackoff {
                    model: "beta".into(),
                    secs: 7,
                },
                503,
                "this port failed to start beta recently; ask again in 7 s".into(),
            ),
            (
                GatewayError::SwitchRefused(std::sync::Arc::new(
                    crate::protocol::routing::SwitchRefusal {
                        status: 502,
                        code: GatewayCode::BackendClosed,
                        message: "the backend closed the connection".into(),
                        retry_after: None,
                    },
                )),
                502,
                "the backend closed the connection".into(),
            ),
            (
                GatewayError::DuplicateModelKey,
                400,
                "the request body names a model more than once; name one model".into(),
            ),
            (
                GatewayError::MalformedBody,
                400,
                "the request body is not a JSON object this port can read".into(),
            ),
            (
                GatewayError::IdentityMismatch {
                    answered: "served-somewhere-else".into(),
                    routed: "served-alpha".into(),
                },
                502,
                "the backend answered as served-somewhere-else, not the routed model served-alpha"
                    .into(),
            ),
            // The refusal a client reads is one sentence, not a run of spaces.
            (
                GatewayError::SwitchRateLimited { max: 6, secs: 12 },
                503,
                "this port starts 6 model switches at most per minute; this one is beyond them, ask again in 12 s".into(),
            ),
            // The words name the keyring and the remedy, carry no value, and the status
            // is the port's own 503.
            (
                GatewayError::GatewayTokenUnavailable,
                503,
                "this port has no bearer token to answer with: the OS keyring gave the daemon none; \
                 the operator can read the keyring, or set `[settings].gateway_auth = \"off\"` for \
                 a loopback bind".into(),
            ),
            (GatewayError::NotAuthorised, 401, "this port demands a bearer token; the request presented none it accepts".into()),
            (GatewayError::HostForbidden, 403, "the Host or Origin of this request names no address of this port".into()),
        ];
        for (error, status, text) in cases {
            assert_eq!((error.status(), error.to_string()), (status, text));
        }
    }

    /// A client reads these sentences, the launch error shows one of them, and none of them
    /// is a joined string with a run of spaces in the middle of it. Every message of this module,
    /// and the listener refusals beside them, are sentences.
    #[test]
    fn no_gateway_message_is_a_run_of_spaces() {
        let words = [
            GatewayError::SwitchRateLimited { max: 6, secs: 1 }.to_string(),
            GatewayError::GatewayTokenUnavailable.to_string(),
            GatewayError::NotAuthorised.to_string(),
            GatewayError::HostForbidden.to_string(),
            GatewayError::SwitchDwell {
                model: "beta".into(),
                secs: 3,
            }
            .to_string(),
            GatewayError::ModelSwitching {
                model: "beta".into(),
            }
            .to_string(),
            ListenError::NotPublished {
                host: "0.0.0.0".into(),
            }
            .to_string(),
            ListenError::Bind {
                host: "0.0.0.0".into(),
                public: Port::from(8081),
                source: io::Error::other("denied"),
            }
            .to_string(),
        ];
        for text in words {
            assert!(
                !text.contains("  "),
                "a run of spaces is the joined-string tell: {text}"
            );
            assert!(
                !text.contains("          "),
                "the ten-space run the review found: {text}"
            );
            assert!(
                text.chars()
                    .next()
                    .is_some_and(|first| !first.is_whitespace()),
                "the sentence starts with a word: {text}"
            );
            assert!(
                !text.contains("gateway-token-"),
                "no token value rides a message: {text}"
            );
        }
        assert!(
            ListenError::NotPublished {
                host: "0.0.0.0".into()
            }
            .to_string()
            .contains("gateway_auth = off"),
            "the launch error names the key, in one sentence"
        );
    }

    /// Every failure of the gateway answers with a machine-readable `code`, and the
    /// routing refusals carry their own words.
    #[test]
    fn every_failure_names_its_code() {
        let cases = [
            (
                GatewayError::GatewayTokenUnavailable,
                "gateway_token_unavailable",
            ),
            (
                GatewayError::ModelNotFound {
                    name: "gamma".into(),
                },
                "model_not_found",
            ),
            (
                GatewayError::ModelNotServed {
                    name: "beta".into(),
                    served: Some("alpha".into()),
                },
                "model_not_served",
            ),
            (GatewayError::DuplicateModelKey, "duplicate_model_key"),
            (GatewayError::MalformedBody, "malformed_json"),
            (GatewayError::InvalidMessages("why"), "invalid_request"),
            (
                GatewayError::IdentityMismatch {
                    answered: "other".into(),
                    routed: "served-alpha".into(),
                },
                "identity_mismatch",
            ),
            (GatewayError::QueueTimedOut, "queue_timeout"),
            (
                GatewayError::SwitchFellBack {
                    model: "beta".into(),
                    cause: "the spawn failed".into(),
                    serving: "alpha".into(),
                },
                "model_unavailable",
            ),
            (
                GatewayError::SwitchFailed {
                    model: "beta".into(),
                    cause: "the spawn failed".into(),
                },
                "model_unavailable",
            ),
            (
                GatewayError::CredentialRefused {
                    model: "beta".into(),
                    cause: "the keyring refused".into(),
                },
                "model_unavailable",
            ),
            (
                GatewayError::SwitchRejected {
                    model: "beta".into(),
                    cause: "the row cannot start".into(),
                },
                "conflict",
            ),
            (
                GatewayError::SwitchDwell {
                    model: "beta".into(),
                    secs: 12,
                },
                "switch_dwell",
            ),
            (
                GatewayError::SwitchBackoff {
                    model: "beta".into(),
                    secs: 7,
                },
                "switch_backoff",
            ),
            (
                GatewayError::ModelSwitching {
                    model: "beta".into(),
                },
                "model_switching",
            ),
            (GatewayError::HostStopped, "daemon_stopped"),
            (
                GatewayError::Admission(AdmissionError::Stopped),
                "model_not_loaded",
            ),
            (GatewayError::LifecycleOwned, "lifecycle_owned"),
            (GatewayError::BackendClosed, "backend_closed"),
            (GatewayError::BodyTooLarge { limit: 16 }, "body_too_large"),
        ];
        for (error, word) in cases {
            assert_eq!(error.code().to_string(), word, "{error}");
        }
    }

    /// The host's cause reaches the log through `detail()` — for the failures that
    /// carry one — and never through `Display`, and a refusal whose detail is `None` is a
    /// failure the gateway answers with its own words alone.
    #[test]
    fn the_log_door_carries_the_cause_the_wire_does_not() {
        for (error, detail) in [
            (
                GatewayError::SwitchFailed {
                    model: "beta".into(),
                    cause: "backend executable missing: /synthetic/dir/program".into(),
                },
                Some("backend executable missing: /synthetic/dir/program".to_owned()),
            ),
            (
                GatewayError::CredentialRefused {
                    model: "beta".into(),
                    cause: "the Secret Service keyring could not be asked".into(),
                },
                Some("the Secret Service keyring could not be asked".to_owned()),
            ),
            (
                GatewayError::SwitchRejected {
                    model: "beta".into(),
                    cause: "model beta is not in the catalog".into(),
                },
                Some("model beta is not in the catalog".to_owned()),
            ),
            (
                GatewayError::SwitchFellBack {
                    model: "beta".into(),
                    cause: "spawn /synthetic/dir/program failed".into(),
                    serving: "alpha".into(),
                },
                Some(
                    "beta did not start: spawn /synthetic/dir/program failed; the fallback alpha is running"
                        .to_owned(),
                ),
            ),
            (
                GatewayError::SwitchDwell {
                    model: "beta".into(),
                    secs: 12,
                },
                None,
            ),
            (
                GatewayError::SwitchBackoff {
                    model: "beta".into(),
                    secs: 7,
                },
                None,
            ),
        ] {
            assert_eq!(error.detail(), detail, "{error}");
            assert!(!error.to_string().contains("/synthetic"), "{error}");
        }
    }

    #[test]
    fn listener_error_text_is_unchanged() {
        let io = || io::Error::other("denied");
        let cases = [
            (
                ListenError::PublicPortZero,
                "public inference port must be nonzero".to_owned(),
            ),
            (ListenError::Runtime(io()), "gateway runtime: denied".into()),
            (
                ListenError::PortCollision,
                "private backend port collides with a public endpoint".into(),
            ),
            (
                ListenError::ResolveHost(io()),
                "resolve public inference host: denied".into(),
            ),
            (
                ListenError::NoAddress,
                "public inference host resolves to no address".into(),
            ),
            (
                ListenError::Bind {
                    host: "127.0.0.1".into(),
                    public: Port::from(8080),
                    source: io(),
                },
                "bind public inference 127.0.0.1:8080: denied".into(),
            ),
            (
                // A port another program holds is one refusal with one wording,
                // which names the port and both ways to move it.
                ListenError::bind(
                    "127.0.0.1",
                    Port::from(8190),
                    io::Error::new(io::ErrorKind::AddrInUse, "in use"),
                ),
                "public inference port 127.0.0.1:8190 is already used by another program on this PC: choose another port in the settings (Expert, Gateway) or with `default_port` under `[settings]` of the catalog, or close the program that uses it".into(),
            ),
            (
                ListenError::NonBlocking(io()),
                "gateway nonblocking: denied".into(),
            ),
            (ListenError::Register(io()), "denied".into()),
            (
                ListenError::PortInUse {
                    host: "127.0.0.1".into(),
                    public: Port::from(8083),
                },
                "public inference port 127.0.0.1:8083 is already used by another program on this PC: choose another port in the settings (Expert, Gateway) or with `default_port` under `[settings]` of the catalog, or close the program that uses it".into(),
            ),
            (
                ListenError::RestoreFailed {
                    error: Box::new(ListenError::PortCollision),
                    restore: Box::new(ListenError::NoAddress),
                },
                "private backend port collides with a public endpoint; previous public listener restoration failed: public inference host resolves to no address"
                    .into(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }
}
