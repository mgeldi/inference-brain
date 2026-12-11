//! The `code` of a gateway refusal: the machine-readable word beside the `message` a client reads.
//!
//! The public inference port answers every refusal of its own in one JSON shape
//! (`crate::inference_gateway::reply`), and the words of its `code` key are these. A code is a
//! word a client acts on: `model_not_found` says the name in the request is not one this port
//! has, `model_switching` says the port is bringing the model the request named up and to ask
//! again in half a minute, `gpu_lease_active` and `queue_timeout` say what waiting would buy.
//! The `message` stays the
//! sentence for a person, and the `type` stays `inference_gateway`, so the three keys tell a
//! client what it is looking at: the shape gains a key, it loses none.
//!
//! The words are the written spec (`docs/control-api.md`): a client of the port matches on them,
//! so one is added, never renamed. A refusal whose cause the gateway cannot name more exactly has
//! a word of its own per cause, which is why this enum has one variant per code and no string
//! field (style rule 3).
//!
//! The codes are data at the bottom of the layering (L1): the gateway (L3) maps its own error
//! enum and the phases of `hibernation` onto them, and the answer is built from what it maps to.
//!
//! The same module holds the body of the local read `GET /gateway` ([`GatewayDto`]): where the
//! public port stands, its auth mode, and whether the bind reaches the world. The read is the
//! operator's; the bearer token that guards the port is not in it, in any shape.

use super::status::wire_enum;
use std::fmt;
use std::str::FromStr;

/// The `code` of a refusal of the public inference port. Every word the port answers with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GatewayCode {
    // ---- the model a request names
    /// 404: the name is not a key, an alias or a served id of this port's catalog.
    ModelNotFound,
    /// 409: the name is a routable model, and the launch does not run it. The word stays, and the
    /// port no longer answers with it: a routable name the port does not answer for is the switch,
    /// answered by `model_switching` when the port will not drain in time.
    ModelNotServed,
    /// 409: the name is a role, and the model it names cannot be launched in the mode the role
    /// asks for — the name routes, the mode does not (R-7). Asking again changes nothing: the
    /// pair is the catalog's, and it is not a state of the launch.
    ModeNotApplied,
    /// 400: the request carries a picture, and the model it is routed to runs without a picture
    /// reader, or its engine reads none. Asking again with the picture changes nothing; the port
    /// forwards nothing and starts no switch for it.
    VisionUnavailable,
    /// 400: the body names a model more than once at its top level.
    DuplicateModelKey,
    /// 400: the top level of the body could not be read, so the port has no name to route.
    MalformedJson,
    /// 502: the answer of the routed request names a model other than the one it was routed to.
    IdentityMismatch,

    // ---- the state of the launch
    /// 503: the operator stopped the model, and asking again does not bring it back.
    StoppedByUser,
    /// 503: the tray's model loading pause is on.
    ModelLoadingPaused,
    /// 503 with `Retry-After: 30`: a GPU lease owns the card.
    GpuLeaseActive,
    /// 503 with `Retry-After: 30`: the port is switching to the model a routed request asked for,
    /// or the switch did not start in its bound.
    ModelSwitching,
    /// 503 with `Retry-After` of the seconds left: the model that is loaded became ready less
    /// than the dwell ago and is not idle, and the port will not switch it away.
    SwitchDwell,
    /// 503 with `Retry-After: 30`: the port failed to start this model a moment ago, and a
    /// routed switch to it is refused for the window.
    SwitchBackoff,
    /// 503: the daemon is going down.
    ShuttingDown,
    /// 503: the model failed to start, or its backend is gone.
    ModelUnavailable,
    /// 503: no model is loaded, and none of the states above says why.
    ModelNotLoaded,
    /// 504: the request gave up waiting for its turn.
    QueueTimeout,
    /// 503: the host is gone, so the daemon is stopping.
    DaemonStopped,
    /// 503: the request's lifecycle generation ended under it.
    StaleAuthority,
    /// 409: the lifecycle host refused while the request still held authority.
    Conflict,
    /// 503: the lifecycle host refused, and said why.
    Unavailable,
    /// 500: the host's worker did not finish.
    Internal,
    /// 409: loading and unloading belong to the control socket.
    LifecycleOwned,
    /// 503: a native slot mutation needs a backend that is already loaded.
    SlotMutationNeedsLoaded,

    // ---- who may ask, and of what address (R-1, R-8)
    /// 401 with `WWW-Authenticate: Bearer`: no bearer token, or not this port's. Checked after
    /// the head and **before the body is read**, so the body budget is never open to a peer the
    /// port will not serve (R-8: every peer, the clients on this machine included).
    NotAuthorised,
    /// 403: the `Host` names no address of this port — not the bound host, not a loopback name,
    /// not the `host:port` form, not an entry of `gateway_allowed_hosts` — or the `Origin` of a
    /// request is present and names one. The DNS-rebinding rule; the gate is
    /// HTTP/1.1-only, so the header is the whole of what the client claims to be addressed as.
    HostForbidden,
    /// 503 with a `Retry-After` of the whole seconds left in the window, **rounded up** and at
    /// least 1: the routed switches of this gateway have used up
    /// `[settings].gateway_switch_max_per_minute`. The window counts the
    /// attempts that **start**, once each, taken atomically when a leader opens one; a place is
    /// given back when the host refuses before it stops anything. The request starts nothing and
    /// fences nothing.
    SwitchRateLimited,
    /// 503 with **no** `Retry-After`: the port is in token mode and the daemon holds no token to
    /// compare against, because the OS keyring could not be read, or refused the store of a first
    /// start. Nothing was generated and nothing is kept in memory, so every request of
    /// this port answers the same way until the operator's keyring works; the words name the
    /// keyring and the remedy, and no answer carries a token.
    GatewayTokenUnavailable,

    // ---- what the client sent
    /// 413: the body is over the size the gateway reads.
    BodyTooLarge,
    /// 503 with `Retry-After: 1`: the gateway holds as many body bytes as it may.
    BodyBufferFull,
    /// 503 with `Retry-After: 1`: the client's address holds as many as it may.
    BodyShareFull,
    /// 503 with `Retry-After: 1`: the gateway has as many open connections as it may.
    ConnectionsFull,
    /// 503 with `Retry-After: 1`: the client's address has as many open connections as it may.
    PeerConnectionsFull,
    /// 503 with `Retry-After: 1`: the slot ledger of this endpoint has all its slots running and
    /// its line has no place left for this request (R-9) — the capacity hint, one second,
    /// because a slot is soon free.
    SlotsFull,
    /// 400: hyper could not parse the request head, so the gateway answered in its place.
    InvalidRequest,
    /// 414: the request target is longer than the gateway forwards.
    TargetTooLong,
    /// 431: the request head is over the size or the header count the gateway reads.
    HeadersTooLarge,
    /// 408: the upload stalled, or outlasted the gateway's wait.
    UploadTimedOut,
    /// 499: the client closed its connection during the upload. No answer reaches anyone; the word
    /// is what the event log and a caller that maps the failure to a code get.
    ClientDisconnected,
    /// 400: the body is not a body (a broken chunk).
    BodyUnreadable,
    /// 400: the conversation ID header is not text.
    InvalidConversationHeader,
    /// 400: the request target cannot be forwarded.
    InvalidTarget,

    // ---- the backend behind the gateway
    /// 502: nothing listens on the private port of the launch.
    BackendConnect,
    /// 502: the connection to the backend was not usable as HTTP.
    BackendHandshake,
    /// 502: the backend ended the connection before it answered.
    BackendClosed,
    /// 502: sending the request to the backend failed.
    BackendRequest,
    /// 502: the task that forwards a request ended without an answer.
    UpstreamStopped,
    /// 502: the lifecycle moved on before the request reached the backend.
    CancelledBeforeDispatch,
}

impl GatewayCode {
    /// Every code, in the order they are listed here.
    #[cfg(test)]
    pub(crate) const ALL: &'static [Self] = &[
        Self::ModelNotFound,
        Self::ModelNotServed,
        Self::ModeNotApplied,
        Self::VisionUnavailable,
        Self::DuplicateModelKey,
        Self::MalformedJson,
        Self::IdentityMismatch,
        Self::StoppedByUser,
        Self::ModelLoadingPaused,
        Self::GpuLeaseActive,
        Self::ModelSwitching,
        Self::SwitchDwell,
        Self::SwitchBackoff,
        Self::ShuttingDown,
        Self::ModelUnavailable,
        Self::ModelNotLoaded,
        Self::QueueTimeout,
        Self::DaemonStopped,
        Self::StaleAuthority,
        Self::Conflict,
        Self::Unavailable,
        Self::Internal,
        Self::LifecycleOwned,
        Self::SlotMutationNeedsLoaded,
        Self::NotAuthorised,
        Self::HostForbidden,
        Self::SwitchRateLimited,
        Self::GatewayTokenUnavailable,
        Self::BodyTooLarge,
        Self::BodyBufferFull,
        Self::BodyShareFull,
        Self::ConnectionsFull,
        Self::PeerConnectionsFull,
        Self::SlotsFull,
        Self::InvalidRequest,
        Self::TargetTooLong,
        Self::HeadersTooLarge,
        Self::UploadTimedOut,
        Self::ClientDisconnected,
        Self::BodyUnreadable,
        Self::InvalidConversationHeader,
        Self::InvalidTarget,
        Self::BackendConnect,
        Self::BackendHandshake,
        Self::BackendClosed,
        Self::BackendRequest,
        Self::UpstreamStopped,
        Self::CancelledBeforeDispatch,
    ];

    /// The word a client matches on.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::ModelNotFound => "model_not_found",
            Self::ModelNotServed => "model_not_served",
            Self::ModeNotApplied => "mode_not_applied",
            Self::VisionUnavailable => "vision_unavailable",
            Self::DuplicateModelKey => "duplicate_model_key",
            Self::MalformedJson => "malformed_json",
            Self::IdentityMismatch => "identity_mismatch",
            Self::StoppedByUser => "stopped_by_user",
            Self::ModelLoadingPaused => "model_loading_paused",
            Self::GpuLeaseActive => "gpu_lease_active",
            Self::ModelSwitching => "model_switching",
            Self::SwitchDwell => "switch_dwell",
            Self::SwitchBackoff => "switch_backoff",
            Self::ShuttingDown => "shutting_down",
            Self::ModelUnavailable => "model_unavailable",
            Self::ModelNotLoaded => "model_not_loaded",
            Self::QueueTimeout => "queue_timeout",
            Self::DaemonStopped => "daemon_stopped",
            Self::StaleAuthority => "stale_authority",
            Self::Conflict => "conflict",
            Self::Unavailable => "unavailable",
            Self::Internal => "internal",
            Self::LifecycleOwned => "lifecycle_owned",
            Self::SlotMutationNeedsLoaded => "slot_mutation_needs_loaded",
            Self::NotAuthorised => "not_authorised",
            Self::HostForbidden => "host_forbidden",
            Self::SwitchRateLimited => "switch_rate_limited",
            Self::GatewayTokenUnavailable => "gateway_token_unavailable",
            Self::BodyTooLarge => "body_too_large",
            Self::BodyBufferFull => "body_buffer_full",
            Self::BodyShareFull => "body_share_full",
            Self::ConnectionsFull => "connections_full",
            Self::PeerConnectionsFull => "peer_connections_full",
            Self::SlotsFull => "slots_full",
            Self::InvalidRequest => "invalid_request",
            Self::TargetTooLong => "target_too_long",
            Self::HeadersTooLarge => "headers_too_large",
            Self::UploadTimedOut => "upload_timed_out",
            Self::ClientDisconnected => "client_disconnected",
            Self::BodyUnreadable => "body_unreadable",
            Self::InvalidConversationHeader => "invalid_conversation_header",
            Self::InvalidTarget => "invalid_target",
            Self::BackendConnect => "backend_connect",
            Self::BackendHandshake => "backend_handshake",
            Self::BackendClosed => "backend_closed",
            Self::BackendRequest => "backend_request",
            Self::UpstreamStopped => "upstream_stopped",
            Self::CancelledBeforeDispatch => "cancelled_before_dispatch",
        }
    }
}

/// A code word this build does not know: the refusal of [`FromStr`], with a sentence a reporter
/// can print (a code is read from a wire, and a reader that cannot name what it read says so).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a code word of the public inference port")]
pub(crate) struct UnknownCodeWord;

impl FromStr for GatewayCode {
    type Err = UnknownCodeWord;

    fn from_str(word: &str) -> Result<Self, Self::Err> {
        Ok(match word {
            "model_not_found" => Self::ModelNotFound,
            "model_not_served" => Self::ModelNotServed,
            "mode_not_applied" => Self::ModeNotApplied,
            "vision_unavailable" => Self::VisionUnavailable,
            "duplicate_model_key" => Self::DuplicateModelKey,
            "malformed_json" => Self::MalformedJson,
            "identity_mismatch" => Self::IdentityMismatch,
            "stopped_by_user" => Self::StoppedByUser,
            "model_loading_paused" => Self::ModelLoadingPaused,
            "gpu_lease_active" => Self::GpuLeaseActive,
            "model_switching" => Self::ModelSwitching,
            "switch_dwell" => Self::SwitchDwell,
            "switch_backoff" => Self::SwitchBackoff,
            "shutting_down" => Self::ShuttingDown,
            "model_unavailable" => Self::ModelUnavailable,
            "model_not_loaded" => Self::ModelNotLoaded,
            "queue_timeout" => Self::QueueTimeout,
            "daemon_stopped" => Self::DaemonStopped,
            "stale_authority" => Self::StaleAuthority,
            "conflict" => Self::Conflict,
            "unavailable" => Self::Unavailable,
            "internal" => Self::Internal,
            "lifecycle_owned" => Self::LifecycleOwned,
            "slot_mutation_needs_loaded" => Self::SlotMutationNeedsLoaded,
            "not_authorised" => Self::NotAuthorised,
            "host_forbidden" => Self::HostForbidden,
            "switch_rate_limited" => Self::SwitchRateLimited,
            "gateway_token_unavailable" => Self::GatewayTokenUnavailable,
            "body_too_large" => Self::BodyTooLarge,
            "body_buffer_full" => Self::BodyBufferFull,
            "body_share_full" => Self::BodyShareFull,
            "connections_full" => Self::ConnectionsFull,
            "peer_connections_full" => Self::PeerConnectionsFull,
            "slots_full" => Self::SlotsFull,
            "invalid_request" => Self::InvalidRequest,
            "target_too_long" => Self::TargetTooLong,
            "headers_too_large" => Self::HeadersTooLarge,
            "upload_timed_out" => Self::UploadTimedOut,
            "client_disconnected" => Self::ClientDisconnected,
            "body_unreadable" => Self::BodyUnreadable,
            "invalid_conversation_header" => Self::InvalidConversationHeader,
            "invalid_target" => Self::InvalidTarget,
            "backend_connect" => Self::BackendConnect,
            "backend_handshake" => Self::BackendHandshake,
            "backend_closed" => Self::BackendClosed,
            "backend_request" => Self::BackendRequest,
            "upstream_stopped" => Self::UpstreamStopped,
            "cancelled_before_dispatch" => Self::CancelledBeforeDispatch,
            _ => return Err(UnknownCodeWord),
        })
    }
}

impl fmt::Display for GatewayCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

wire_enum! {
    /// The word `[settings].gateway_auth` writes and the `GET /gateway` read answers: how the
    /// public port guards itself. The `off` word is honoured for a loopback bind only (
    /// LAN exposure is explicit, and a non-loopback bind without a token is not published).
    /// Never the token: the read names the mode; the secret stays in the keyring and in memory.
    GatewayAuthWord {
        /// Every peer presents the bearer token (R-8).
        Token = "token",
        /// No token is demanded; the bind is loopback (a non-loopback bind of an open port is
        /// published nowhere).
        Off = "off",
    }
}

/// The body of the local read `GET /gateway`: where the public inference port stands, and how
/// it guards itself. The five keys are the whole of the document; a token value is **not** one
/// of them.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct GatewayDto {
    /// Whether the gateway is listening at all.
    pub listening: bool,
    /// The bound host of the public listener — the host the plan named. Empty while none is.
    pub address: String,
    /// The public port it listens on. `0` while none is.
    pub port: u16,
    /// The mode of `[settings].gateway_auth`, as the daemon runs it.
    pub auth: GatewayAuthWord,
    /// Whether the bind reaches beyond this machine (true only of a published
    /// non-loopback bind, which is a bind with a token).
    pub lan_exposed: bool,
}

impl Default for GatewayDto {
    /// The state of a daemon that has served no public port (yet): nothing listens, and `auth`
    /// names the mode the port is **built in** — `token`, the product's default. The idle
    /// read said `off` beside `listening: false`, which is the pair a client reads as an open
    /// port at rest: a mode that is not in force says nothing about a port that is not bound,
    /// while the default is the honest answer for a daemon that has not been told otherwise.
    fn default() -> Self {
        Self {
            listening: false,
            address: String::new(),
            port: 0,
            auth: GatewayAuthWord::Token,
            lan_exposed: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words are the ones `docs/control-api.md` states, every code has one, no two codes share
    /// one, and a reader that parses a word gets the code it names.
    #[test]
    fn every_code_has_its_word_and_a_reader_that_reads_it_back() {
        let mut words = std::collections::BTreeSet::new();
        for code in GatewayCode::ALL {
            let word = code.as_str();
            assert!(words.insert(word), "{word} is the word of two codes");
            assert_eq!(word.parse::<GatewayCode>().unwrap(), *code);
            assert_eq!(code.to_string(), word);
        }
    }

    /// The `GET /gateway` document: five keys, the mode word and the exposure fact, and no
    /// place a token could ride.
    #[test]
    fn the_gateway_read_names_the_mode_and_carries_no_token() {
        let doc = crate::protocol::to_value(&GatewayDto {
            listening: true,
            address: "127.0.0.1".into(),
            port: 8081,
            auth: GatewayAuthWord::Token,
            lan_exposed: false,
        });
        assert_eq!(
            doc.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["listening", "address", "port", "auth", "lan_exposed"]
        );
        assert_eq!(doc["auth"], serde_json::json!("token"));
        assert_eq!(GatewayAuthWord::KNOWN.len(), 2, "token and off");
        assert!(
            !doc.to_string().contains("token\" : \"synthetic"),
            "the document has no value-shaped token key: {doc}"
        );
        // The idle read names the mode the port is built in, not the open one: `off`
        // beside `listening: false` is what a client read as an open port at rest.
        let idle = GatewayDto::default();
        assert!(!idle.listening);
        assert_eq!(idle.auth, GatewayAuthWord::Token);
        assert!(!idle.lan_exposed);
        assert_eq!(
            crate::protocol::to_value(&idle)["auth"],
            serde_json::json!("token"),
            "and the document says so"
        );
    }

    #[test]
    fn a_word_this_build_does_not_know_is_a_refusal_to_parse_it() {
        for word in ["", "model", "ModelNotFound", "model-not-found", "stopped"] {
            assert_eq!(
                word.parse::<GatewayCode>(),
                Err(UnknownCodeWord),
                "{word} is not a code of this build"
            );
        }
    }
}
