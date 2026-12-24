//! The body of `GET /status`: what the daemon says about its model, the approval sidecar, GPU
//! leases, recovery and the transition in flight.
//!
//! The daemon builds a [`StatusDto`] and serializes it; the clients read the same type, so the
//! keys, their nesting, `null` against absent and number against string are defined once. The
//! files in `tests/fixtures/protocol/` pin the bytes.
//!
//! Every closed set of words is an enum. The enums a client reads carry an `Unknown` variant
//! that deserializes any other word, so a daemon that is newer than the client does not make
//! its status unreadable. `Unknown` is for reading only: the daemon never builds it.
//!
//! A reader is tolerant by design: a key that is missing reads as its default, so does a
//! `null` where the type has no `Option` (see [`super::de::null_default`]), and a key the type
//! does not know is ignored. A value of the wrong type is still an error.
use super::de::null_default;
use super::hibernation::{CacheUsageDto, HibernationPolicyDto};
use super::request_telemetry::RequestTelemetryDto;
use serde::{Deserialize, Serialize};

/// An enum of the words a field takes on the wire, with the `Unknown` variant for any other
/// word and `Display` / `as_str` giving the wire word back.
macro_rules! wire_enum {
    (
        $(#[$meta:meta])*
        $name:ident { $($(#[$variant_meta:meta])* $variant:ident = $wire:literal),+ $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(
            Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
        )]
        pub(crate) enum $name {
            $($(#[$variant_meta])* #[serde(rename = $wire)] $variant,)+
            /// A word this build does not know, a missing key or a `null`. Read from a newer
            /// daemon, never written by ours; it is written as `unknown`, the word `Display`
            /// gives, so a client that passes a status on does not pass on a capitalized one.
            #[default]
            #[serde(other, rename = "unknown")]
            Unknown,
        }

        impl $name {
            /// Every word the daemon writes, in the order the type lists them.
            #[cfg(test)]
            pub(crate) const KNOWN: &'static [Self] = &[$(Self::$variant,)+];

            /// The word on the wire (`unknown` for [`Self::Unknown`]).
            pub(crate) const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire,)+
                    Self::Unknown => "unknown",
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}
pub(crate) use wire_enum;

wire_enum! {
    /// Whether the primary model's process is up. `Crashed` is a running process whose native
    /// engine is gone (`startup.state` is `unavailable`).
    ProcessState {
        Running = "running",
        Stopped = "stopped",
        Crashed = "crashed",
    }
}

wire_enum! {
    /// How far a launch got. `Cancelled` is a launch that was stopped, crashed or lent: the
    /// status keeps the last startup of a model that is no longer running.
    StartupState {
        Starting = "starting",
        MainLoop = "main_loop",
        RestoringCache = "restoring_cache",
        Ready = "ready",
        Failed = "failed",
        Unavailable = "unavailable",
        Cancelled = "cancelled",
    }
}

impl StartupState {
    /// Whether the model is still loading, the only time `startup.progress` exists. This and
    /// [`Self::is_ready`] are the one place the startup words are read as loading or ready: the
    /// control plane and the TUI's data ask them. The tray and the cockpit ask the wider
    /// [`StatusDto::is_loading_in`] instead: a process that is up in any state but `ready`, or
    /// a start or a stop in flight.
    pub(crate) const fn is_loading(self) -> bool {
        matches!(self, Self::Starting | Self::MainLoop | Self::RestoringCache)
    }

    pub(crate) const fn is_ready(self) -> bool {
        matches!(self, Self::Ready)
    }
}

wire_enum! {
    /// The step of the model transition (switch, stop, restart) the daemon is in.
    TransitionPhase {
        Idle = "idle",
        Spawning = "spawning",
        Loading = "loading",
        RestoringCache = "restoring_cache",
        Ready = "ready",
        Failed = "failed",
        Stopping = "stopping",
        SavingCache = "saving_cache",
        ReleasingGpu = "releasing_gpu",
    }
}

impl TransitionPhase {
    /// Whether a start or a stop is in progress. The model being up, down or failed is not.
    pub(crate) const fn is_moving(self) -> bool {
        matches!(
            self,
            Self::Spawning
                | Self::Loading
                | Self::RestoringCache
                | Self::Stopping
                | Self::SavingCache
                | Self::ReleasingGpu
        )
    }
}

wire_enum! {
    /// `transition.state`: whether a transition is in flight.
    TransitionState {
        Idle = "idle",
        Running = "running",
    }
}

wire_enum! {
    /// The approval sidecar: `disabled` when the catalog names none.
    ApprovalState {
        Disabled = "disabled",
        Running = "running",
        Stopped = "stopped",
    }
}

wire_enum! {
    /// What the hibernation policy and the parked model are doing.
    HibernationState {
        Stopped = "stopped",
        Waking = "waking",
        Disabled = "disabled",
        Loaded = "loaded",
        Saving = "saving",
        Sleeping = "sleeping",
        Leased = "leased",
        Unavailable = "unavailable",
        Shutdown = "shutdown",
    }
}

wire_enum! {
    /// What the supervisor did about a model that failed.
    RecoveryAction {
        StayedStopped = "stayed_stopped",
        Fallback = "fallback",
    }
}

wire_enum! {
    /// Why the model failed.
    RecoveryCause {
        StartFailure = "start_failure",
        UnexpectedExit = "unexpected_exit",
    }
}

/// `refused_load`: a request the loading pause turned away.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct RefusedLoadDto {
    /// Moves when there is another refusal to tell: at most once in five minutes.
    pub number: u64,
    /// What the program calls itself (its `User-Agent`, cut short), when it says.
    pub client: Option<String>,
}

/// `GET /status`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct StatusDto {
    #[serde(deserialize_with = "null_default")]
    pub state: ProcessState,
    pub model: Option<String>,
    pub preset: Option<String>,
    /// The routing policy the running gateway was started with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway_routing: Option<crate::config::GatewayRouting>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub model_loading_paused: bool,
    /// The last request the standing pause turned away that is worth telling the owner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused_load: Option<RefusedLoadDto>,
    /// Whether the running launch's line loads draft layers of their own (Strata's `--mtp`, kept
    /// only while its folder is complete, `backends::strata_mtp`): what the window says of
    /// look-ahead for the model that runs, and whether a setup that made those layers restarts it.
    /// Written only when true.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub draft_layers: bool,
    /// The port clients talk to: the inference gateway's when one fronts the backend.
    pub port: Option<u16>,
    /// The port the backend process listens on.
    pub backend_port: Option<u16>,
    #[serde(deserialize_with = "null_default")]
    pub hibernation: HibernationDto,
    /// The display name of the backend, not its kind.
    pub backend: Option<String>,
    pub pid: Option<u32>,
    pub pid_start_time: Option<u64>,
    pub process_generation: Option<u64>,
    #[serde(deserialize_with = "null_default")]
    pub approval: ApprovalDto,
    #[serde(deserialize_with = "null_default")]
    pub fallback_model: String,
    pub recovery: Option<RecoveryDto>,
    #[serde(deserialize_with = "null_default")]
    pub lease: LeaseDto,
    #[serde(deserialize_with = "null_default")]
    pub last_event: String,
    pub log_dir: Option<String>,
    pub last_crash_log_dir: Option<String>,
    pub startup: Option<StartupDto>,
    /// Where the loaded model's request figures come from, why the engine gives none when it
    /// does not, and what the public port counted of its requests.
    #[serde(deserialize_with = "null_default")]
    pub request_telemetry: RequestTelemetryDto,
    /// Filled in by the control plane when it serves the document; the supervisor leaves it
    /// `null`, as it does `transition` and `degraded`.
    pub configuration: Option<ConfigurationDto>,
    pub transition: Option<TransitionDto>,
    /// `null` until a lifecycle worker has panicked.
    pub degraded: Option<DegradedDto>,
}

impl StatusDto {
    /// The startup state, `None` when no launch has happened yet.
    pub(crate) fn startup_state(&self) -> Option<StartupState> {
        self.startup.as_ref().map(|startup| startup.state)
    }

    /// The port the backend process itself answers on: the `backend_port` the status states, and
    /// nothing else. `GET /status` has always carried the key, `null` when the model publishes no
    /// port of its own, so a status that has `port` and no `backend_port` has no native port: the
    /// public port is the gateway's, and a read of the backend never goes there.
    pub(crate) fn native_port(&self) -> Option<u16> {
        self.backend_port
    }

    /// Whether the weights of a model process are still being read: the process is up and its
    /// launch is in one of the words that say so ([`StartupState::is_loading`]). The observer's
    /// `startup.progress` stands while this holds, which is a narrower question than
    /// [`Self::is_loading`]: a model whose process is not up is not reading weights.
    pub(crate) fn weights_are_loading(&self) -> bool {
        self.pid.is_some() && self.startup_state().is_some_and(StartupState::is_loading)
    }

    /// Whether the model serves: its launch reached `ready` and the process has not crashed
    /// since. Every client asks this of the startup state through [`StartupState::is_ready`].
    pub(crate) fn is_ready(&self) -> bool {
        self.state != ProcessState::Crashed
            && self.startup_state().is_some_and(StartupState::is_ready)
    }

    /// Whether a model is on its way up or down: the process is up and its launch has not
    /// reached `ready` (whatever else the startup state says), or a start or a stop is in
    /// flight (`transition.phase`). The tray and the cockpit both ask this one question.
    ///
    /// It is wider than [`StartupState::is_loading`], which names only the states in which the
    /// weights are still being read and `startup.progress` exists (the control plane's
    /// question).
    pub(crate) fn is_loading(&self) -> bool {
        self.is_loading_in(self.transition.as_ref())
    }

    /// [`Self::is_loading`] against `transition`, for a client that holds the transition
    /// document apart from the status (the control plane serves both, equal).
    pub(crate) fn is_loading_in(&self, transition: Option<&TransitionDto>) -> bool {
        let coming_up = self.state == ProcessState::Running && !self.is_ready();
        coming_up || transition.is_some_and(|transition| transition.phase.is_moving())
    }
}

/// `startup`: the progress of one launch, kept after the process is gone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct StartupDto {
    #[serde(deserialize_with = "null_default")]
    pub state: StartupState,
    #[serde(deserialize_with = "null_default")]
    pub elapsed_ms: u64,
    pub main_loop_ms: Option<u64>,
    pub slots_idle_ms: Option<u64>,
    pub ready_ms: Option<u64>,
    pub last_marker: Option<String>,
    pub last_error: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub deadline_exceeded: bool,
    pub prompt_cache: Option<PromptCacheDto>,
    /// How far the weights got, while the model is loading; absent otherwise. Added by the
    /// control plane's observer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<LoadProgressDto>,
}

/// `startup.prompt_cache`: what the restore of a saved prompt did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PromptCacheDto {
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub bytes: u64,
    #[serde(deserialize_with = "null_default")]
    pub duration_ms: u64,
    pub detail: Option<String>,
}

/// `startup.progress`. A field whose source is unknown is left out: a process the card does
/// not list has an unknown VRAM, not a zero one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LoadProgressDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vram_mib: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_mib: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_bytes_per_s: Option<u64>,
}

/// `approval`: the sidecar beside the primary model.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ApprovalDto {
    #[serde(deserialize_with = "null_default")]
    pub state: ApprovalState,
    pub model: Option<String>,
    pub port: Option<u16>,
    pub backend: Option<String>,
    pub pid: Option<u32>,
    pub startup: Option<StartupDto>,
}

/// `lease`: the processes that borrowed the GPU, and the reload that waits for the card.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LeaseDto {
    #[serde(deserialize_with = "null_default")]
    pub holders: Vec<HolderDto>,
    pub resume: Option<LeaseResumeDto>,
    /// While leases run: the model the first lease unloaded, which the end of the last one brings
    /// back. Absent when the leases began with nothing loaded (nothing comes back by itself).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restores: Option<String>,
}

/// `lease.holders[]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct HolderDto {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub holder: String,
    #[serde(deserialize_with = "null_default")]
    pub pid: u32,
    pub reason: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub since_ms: u64,
}

/// `lease.resume`: the model that comes back once the card has settled.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LeaseResumeDto {
    #[serde(deserialize_with = "null_default")]
    pub model: String,
    #[serde(deserialize_with = "null_default")]
    pub need_mib: u64,
    pub free_mib: Option<u64>,
    #[serde(deserialize_with = "null_default")]
    pub stable_ms: u64,
}

/// `recovery`: the last model that failed and what was done about it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct RecoveryDto {
    #[serde(deserialize_with = "null_default")]
    pub failed_model: String,
    #[serde(deserialize_with = "null_default")]
    pub cause: RecoveryCause,
    #[serde(deserialize_with = "null_default")]
    pub action: RecoveryAction,
    pub fallback_model: Option<String>,
}

/// `hibernation`. The policy and the cache usage are documents of their own
/// ([`super::hibernation`]) that a client keeps as they came when this build cannot read them;
/// a daemon always writes both, and one that does not reads as `null`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct HibernationDto {
    pub policy: Option<HibernationPolicyDto>,
    #[serde(deserialize_with = "null_default")]
    pub state: HibernationState,
    pub remembered_model: Option<String>,
    pub public_port: Option<u16>,
    /// `none`, `cold_reload` or `native_cache`: how the remembered model comes back.
    #[serde(deserialize_with = "null_default")]
    pub restore_mode: String,
    #[serde(deserialize_with = "null_default")]
    pub queued_requests: u64,
    #[serde(deserialize_with = "null_default")]
    pub running_requests: u64,
    #[serde(deserialize_with = "null_default")]
    pub admitted_requests: u64,
    #[serde(deserialize_with = "null_default")]
    pub idle_ms: u64,
    pub cache_usage: Option<CacheUsageDto>,
    pub blocked_reason: Option<String>,
    /// Whether the sleep that parked the remembered model kept its conversation: `false` for a
    /// model that comes back by loading again, or whose engine did not save it. Written
    /// only when `true`, so a document of every other state reads as it did before the field.
    #[serde(
        deserialize_with = "null_default",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub conversation_kept: bool,
}

impl HibernationDto {
    /// The `restore_mode` of a model that comes back by loading again.
    pub(crate) const COLD_RELOAD: &'static str = "cold_reload";

    pub(crate) fn is_cold_reload(&self) -> bool {
        self.restore_mode == Self::COLD_RELOAD
    }
}

/// `configuration`: the catalog the daemon runs on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ConfigurationDto {
    #[serde(deserialize_with = "null_default")]
    pub generation: u64,
    pub last_error: Option<String>,
    /// Whether an edited catalog waits for the model to stop before it applies.
    #[serde(deserialize_with = "null_default")]
    pub pending: bool,
    /// The catalog file the daemon runs on, absolute as the daemon resolved it; `null` for a daemon
    /// that loaded no catalog file. The desktop app reads it to edit the catalog **of the
    /// daemon it attached to**. Additive: a client reads a daemon that writes none as `null`.
    pub catalog_path: Option<String>,
    /// The overlay path the daemon **would load**, which may not exist: `inference-brain.local.toml`
    /// beside the catalog (the ordinary case is that there is no such file), or the file
    /// `INFERENCE_BRAIN_LOCAL_CONFIG` names, which must exist. Absolute; `null` when the daemon's
    /// catalog came from no file and so has no overlay path of its own.
    pub local_config_path: Option<String>,
    /// Where the daemon looks for the user catalog it layers over the catalog (the `docs/`
    /// configuration reference names the rules), absolute; `null` when the host has no user
    /// configuration directory. The file need not exist: the path is where a write goes.
    pub user_catalog_path: Option<String>,
}

/// `transition`: the switch, stop or restart in flight, or the last one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct TransitionDto {
    #[serde(deserialize_with = "null_default")]
    pub generation: u64,
    #[serde(deserialize_with = "null_default")]
    pub phase: TransitionPhase,
    pub requested_model: Option<String>,
    pub active_model: Option<String>,
    pub error: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub state: TransitionState,
    /// The model the transition is for; the same as `requested_model`.
    pub action: Option<String>,
}

/// `degraded`: a daemon that lost a lifecycle worker to a panic.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct DegradedDto {
    #[serde(deserialize_with = "null_default")]
    pub lifecycle_worker_panics: u64,
    pub last_panic: Option<String>,
}

#[cfg(test)]
impl StatusDto {
    /// Whether any word of the document is one this build does not know. The daemon must never
    /// write one.
    pub(crate) fn has_unknown_word(&self) -> bool {
        let startups = [self.startup.as_ref(), self.approval.startup.as_ref()];
        self.state == ProcessState::Unknown
            || self.hibernation.state == HibernationState::Unknown
            || self.approval.state == ApprovalState::Unknown
            || self.recovery.as_ref().is_some_and(|r| {
                r.cause == RecoveryCause::Unknown || r.action == RecoveryAction::Unknown
            })
            || startups
                .into_iter()
                .flatten()
                .any(|startup| startup.state == StartupState::Unknown)
            || self.transition.as_ref().is_some_and(|t| {
                t.phase == TransitionPhase::Unknown || t.state == TransitionState::Unknown
            })
    }
}
