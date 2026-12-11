//! Why a lifecycle operation of the supervisor failed.
//!
//! [`SupervisorError`] covers starting, stopping and switching the primary and the approval
//! sidecar, the GPU and context-probe leases, hibernation and the conversation archive behind
//! it. The `Display` text of each variant is the message the supervisor reported before the type
//! existed; it reaches the control API, the event log and the status document unchanged. The
//! HTTP status of a reply is a function of the control category an error converts into (see the
//! `From` impl at the end), never of the text.

use crate::control_error::ControlError;
use crate::credentials::CredentialError;
use crate::http_lite::HttpError;
use crate::inference_gateway::ListenError;
use crate::launch::LaunchError;
use crate::prompt_cache::CacheError;
use crate::protocol::preflight::PreflightFacts;
use crate::runtime_modes::ModeError;
use crate::units::Port;
use std::io;
use std::path::PathBuf;

/// What still stands between a staged stop and the next start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum UnconfirmedRelease {
    #[error("owned native process group has not exited")]
    HostGroupAlive,
    #[error("no trustworthy pre-capture GPU baseline")]
    NoGpuBaseline,
    #[error("GPU telemetry has not confirmed the original allocation returned")]
    GpuNotConfirmed,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum SupervisorError {
    // ---- the gates every lifecycle operation passes
    #[error("daemon is shutting down")]
    ShuttingDown,
    #[error("GPU is lent to {holder}")]
    GpuLent { holder: String },
    #[error("primary lifecycle is reserved by an active context probe")]
    PrimaryLifecycleReserved,
    #[error("stale or inactive context probe lifecycle lease")]
    StaleContextProbeLease,

    // ---- the request itself
    #[error(transparent)]
    Launch(#[from] LaunchError),
    #[error(transparent)]
    Mode(#[from] ModeError),
    #[error("mode switch requires a running primary model")]
    ModeNeedsRunningModel,
    #[error("running model is not configured: {model}")]
    ModelNotConfigured { model: String },
    #[error(
        "backend `{backend}` does not support restart-backed runtime modes; current model is {model}"
    )]
    ModeBackendUnsupported {
        backend: &'static str,
        model: String,
    },
    #[error(
        "runtime modes need a llama.cpp row with a `runtime_mode_profile` (a built-in profile: qwen, qwen38, qwen40b, or one the catalog declares); current model is {model}"
    )]
    ModeModelUnsupported { model: String },

    // ---- starting a child
    #[error("staged release is still unconfirmed: {reason}; replacement not started")]
    StagedReleaseUnconfirmed { reason: UnconfirmedRelease },
    #[error(transparent)]
    Gateway(#[from] ListenError),
    #[error("refusing to start model={model}: 127.0.0.1:{port} is unavailable: {source}")]
    PortUnavailable {
        model: String,
        port: Port,
        #[source]
        source: io::Error,
    },
    /// The catalog requires the power-profile hold (`[settings].performance_hold = "required"`)
    /// and the PC would not give it. The words are plain; what the system said is in the daemon
    /// log (`PerformanceState::acquire_host_performance`).
    #[error(
        "The model was not started: the catalog requires this PC to switch to its performance power profile, and it would not. The details are in the daemon log. Setting performance_hold to \"best_effort\" starts models without it."
    )]
    PerformanceHoldRequired,
    #[error("primary process generation exhausted")]
    ProcessGenerationExhausted,
    #[error(transparent)]
    Cache(#[from] CacheError),
    #[error(transparent)]
    Credential(#[from] CredentialError),
    #[error("spawn {}: {source}", .program.display())]
    Spawn {
        program: PathBuf,
        #[source]
        source: io::Error,
    },

    // ---- stopping a child
    /// Stopping the outgoing model failed while a replacement was being started.
    #[error(transparent)]
    StopFailed(Box<SupervisorError>),
    #[error("prompt cache restore did not finish before stop deadline")]
    CacheRestoreUnfinished,
    #[error(
        "staged switch requires confirmed GPU and native host release; replacement not started"
    )]
    StagedStopUnconfirmed,

    // ---- switching and recovering
    #[error("requested model failed: {error}; fallback failed: {fallback}")]
    FallbackFailed {
        error: Box<SupervisorError>,
        fallback: Box<SupervisorError>,
    },
    #[error("serialize crash metadata: {0}")]
    CrashMetadata(#[source] serde_json::Error),
    #[error("write crash bundle {}: {source}", .dir.display())]
    CrashBundle {
        dir: PathBuf,
        #[source]
        source: io::Error,
    },

    // ---- hibernation and the conversation archive
    #[error("hibernation is not configured on this supervisor")]
    HibernationNotConfigured,
    #[error(transparent)]
    Policy(#[from] crate::hibernation_policy::PolicyError),
    #[error("sleeping target no longer has lifecycle authority")]
    SleepingTargetLost,
    #[error("native single-slot configuration is not qualified")]
    NativeSlotNotQualified,
    #[error("backend is absent")]
    BackendAbsent,
    #[error("backend port is absent")]
    BackendPortAbsent,
    #[error(transparent)]
    IdleProbe(HttpError),
    #[error(transparent)]
    IdleProbeJson(serde_json::Error),
    #[error("native runtime does not prove exactly one slot")]
    NativeSlotsNotProven,
    #[error("native slot 0 is busy or unknown")]
    NativeSlotBusy,
    #[error("native inference idle could not be confirmed; context stays loaded")]
    NativeIdleUnconfirmed,
    #[error("conversation cache directory changed; existing archive must remain accounted for")]
    ArchiveDirectoryChanged,
    #[error("conversation archive is not initialised")]
    ArchiveUninitialised,
    #[error("native exporter is missing")]
    NativeExporterMissing,
    #[error(
        "native slot has no tracked restart-safe prompt identity; context stays loaded until a validated generation request"
    )]
    NativeSlotNoIdentity,

    // ---- the status views
    #[error("active launch profile unavailable")]
    ActiveProfileUnavailable,
    #[error("model profile unavailable")]
    ModelProfileUnavailable,

    // ---- the memory preflight
    /// The weights alone exceed the VRAM and the RAM of the machine: refused before the running
    /// model is touched, unless the request carried `"override": true`. The words name the two
    /// figures of that judgement; `facts` is the same finding as the typed object the reply
    /// carries beside them, so a client needs no number out of the sentence.
    #[error(
        "model {model} cannot fit: its weights alone are {weights_mib} MiB and the machine has {machine_mib} MiB of VRAM and RAM together; send \"override\": true (ib switch --override) to start it anyway"
    )]
    PreflightBlocked {
        model: String,
        weights_mib: u64,
        machine_mib: u64,
        facts: Box<PreflightFacts>,
    },

    // ---- the credentials
    /// The keyring refused the credential read that runs **before** the outgoing model stops
    /// (`start_plan`'s under-lock re-read of a `BeforeStop` ask). Nothing has moved: the model
    /// that serves keeps serving, and the routed switch that asked for this launch started no
    /// lifecycle step, so its answer is the credential's own (`GatewayError::CredentialRefused`)
    /// and the switch window takes the attempt's place back. The words are the
    /// `Credential` variant's, and so is the control category: only the moment of the read differs.
    #[error(transparent)]
    CredentialBeforeStop(CredentialError),

    #[error("model loading is paused")]
    ModelLoadingPaused,
}

/// The figures of a refusal that carries the memory preflight's own block, read from the typed
/// error behind the category (`ControlError::inner`), never from the text (rule 3): `None` for
/// every other refusal. The control route writes them beside the code it gives such a refusal.
pub(crate) fn preflight_facts(error: &ControlError) -> Option<&PreflightFacts> {
    match error
        .inner()
        .and_then(|cause| cause.downcast_ref::<SupervisorError>())
    {
        // The payload is boxed to keep the error's size down; the caller reads the figures.
        Some(SupervisorError::PreflightBlocked { facts, .. }) => Some(facts),
        _ => None,
    }
}

/// Whether the refusal carries the memory preflight's own block: read from the typed error
/// behind the category (`ControlError::inner`), never from the text (rule 3). The control route
/// names such a refusal with a code (`protocol::error::PREFLIGHT_BLOCKED`) and the public port
/// hands it back as guidance.
pub(crate) fn is_preflight_block(error: &ControlError) -> bool {
    matches!(
        error
            .inner()
            .and_then(|cause| cause.downcast_ref::<SupervisorError>()),
        Some(SupervisorError::PreflightBlocked { .. })
    )
}

/// The control category of an error the supervisor raised. A call site that needs another
/// category for an error (waking a hibernated target answers with `ControlError::launch`
/// whatever failed) chooses it with the constructors of `ControlError`.
impl From<SupervisorError> for ControlError {
    fn from(error: SupervisorError) -> Self {
        use SupervisorError as E;
        match error {
            E::ShuttingDown => Self::ShuttingDown,
            E::Launch(_)
            | E::Mode(_)
            | E::ModeNeedsRunningModel
            | E::ModelNotConfigured { .. }
            | E::ModeBackendUnsupported { .. }
            | E::ModeModelUnsupported { .. }
            | E::Policy(_) => Self::request_validation(error),
            E::GpuLent { .. }
            | E::ModelLoadingPaused
            | E::PrimaryLifecycleReserved
            | E::StaleContextProbeLease
            | E::StagedReleaseUnconfirmed { .. }
            | E::Gateway(_)
            | E::PortUnavailable { .. }
            | E::PerformanceHoldRequired
            | E::ProcessGenerationExhausted
            | E::PreflightBlocked { .. } => Self::lifecycle_conflict(error),
            E::StopFailed(_) => Self::io(error),
            E::Cache(_)
            | E::Credential(_)
            | E::CredentialBeforeStop(_)
            | E::Spawn { .. }
            | E::CacheRestoreUnfinished
            | E::StagedStopUnconfirmed
            | E::FallbackFailed { .. }
            | E::CrashMetadata(_)
            | E::CrashBundle { .. }
            | E::HibernationNotConfigured
            | E::SleepingTargetLost
            | E::NativeSlotNotQualified
            | E::BackendAbsent
            | E::BackendPortAbsent
            | E::IdleProbe(_)
            | E::IdleProbeJson(_)
            | E::NativeSlotsNotProven
            | E::NativeSlotBusy
            | E::NativeIdleUnconfirmed
            | E::ArchiveDirectoryChanged
            | E::ArchiveUninitialised
            | E::NativeExporterMissing
            | E::NativeSlotNoIdentity
            | E::ActiveProfileUnavailable
            | E::ModelProfileUnavailable => Self::launch(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The figures of the block the two tables below name: the machine of its words, and what
    /// the running model held. The words of the variant name the same two figures.
    fn block_facts() -> PreflightFacts {
        PreflightFacts {
            model: "alpha".to_owned(),
            estimate_mib: None,
            available_mib: Some(30_000),
            weights_mib: Some(100_000),
            vram_total_mib: Some(32_000),
            ram_total_mib: Some(60_000),
            engine_holds_mib: Some(2_000),
        }
    }

    #[test]
    fn error_text_is_unchanged() {
        let io = || io::Error::other("denied");
        let json = serde_json::from_str::<serde_json::Value>("{").unwrap_err();
        let json_text = json.to_string();
        let cases: Vec<(SupervisorError, String)> = vec![
            (
                SupervisorError::ShuttingDown,
                "daemon is shutting down".into(),
            ),
            (
                SupervisorError::GpuLent {
                    holder: "a game".into(),
                },
                "GPU is lent to a game".into(),
            ),
            (
                SupervisorError::PrimaryLifecycleReserved,
                "primary lifecycle is reserved by an active context probe".into(),
            ),
            (
                SupervisorError::StaleContextProbeLease,
                "stale or inactive context probe lifecycle lease".into(),
            ),
            (
                SupervisorError::ModeNeedsRunningModel,
                "mode switch requires a running primary model".into(),
            ),
            (
                SupervisorError::ModelNotConfigured {
                    model: "alpha".into(),
                },
                "running model is not configured: alpha".into(),
            ),
            (
                SupervisorError::ModeBackendUnsupported {
                    backend: "vllm",
                    model: "alpha".into(),
                },
                "backend `vllm` does not support restart-backed runtime modes; current model is alpha"
                    .into(),
            ),
            (
                SupervisorError::ModeModelUnsupported {
                    model: "alpha".into(),
                },
                "runtime modes need a llama.cpp row with a `runtime_mode_profile` (a built-in profile: qwen, qwen38, qwen40b, or one the catalog declares); current model is alpha"
                    .into(),
            ),
            (
                SupervisorError::StagedReleaseUnconfirmed {
                    reason: UnconfirmedRelease::HostGroupAlive,
                },
                "staged release is still unconfirmed: owned native process group has not exited; replacement not started"
                    .into(),
            ),
            (
                SupervisorError::StagedReleaseUnconfirmed {
                    reason: UnconfirmedRelease::NoGpuBaseline,
                },
                "staged release is still unconfirmed: no trustworthy pre-capture GPU baseline; replacement not started"
                    .into(),
            ),
            (
                SupervisorError::StagedReleaseUnconfirmed {
                    reason: UnconfirmedRelease::GpuNotConfirmed,
                },
                "staged release is still unconfirmed: GPU telemetry has not confirmed the original allocation returned; replacement not started"
                    .into(),
            ),
            (
                SupervisorError::Gateway(ListenError::PortCollision),
                "private backend port collides with a public endpoint".into(),
            ),
            (
                SupervisorError::PortUnavailable {
                    model: "alpha".into(),
                    port: Port::from(8081),
                    source: io(),
                },
                "refusing to start model=alpha: 127.0.0.1:8081 is unavailable: denied".into(),
            ),
            (
                SupervisorError::ProcessGenerationExhausted,
                "primary process generation exhausted".into(),
            ),
            (
                SupervisorError::Spawn {
                    program: "/opt/serve".into(),
                    source: io(),
                },
                "spawn /opt/serve: denied".into(),
            ),
            (
                SupervisorError::CacheRestoreUnfinished,
                "prompt cache restore did not finish before stop deadline".into(),
            ),
            (
                SupervisorError::StagedStopUnconfirmed,
                "staged switch requires confirmed GPU and native host release; replacement not started"
                    .into(),
            ),
            (
                SupervisorError::FallbackFailed {
                    error: Box::new(SupervisorError::ShuttingDown),
                    fallback: Box::new(SupervisorError::ModeNeedsRunningModel),
                },
                "requested model failed: daemon is shutting down; fallback failed: mode switch requires a running primary model"
                    .into(),
            ),
            (
                SupervisorError::CrashMetadata(json),
                format!("serialize crash metadata: {json_text}"),
            ),
            (
                SupervisorError::CrashBundle {
                    dir: "/logs/crashes/1".into(),
                    source: io(),
                },
                "write crash bundle /logs/crashes/1: denied".into(),
            ),
            (
                SupervisorError::HibernationNotConfigured,
                "hibernation is not configured on this supervisor".into(),
            ),
            (
                SupervisorError::SleepingTargetLost,
                "sleeping target no longer has lifecycle authority".into(),
            ),
            (
                SupervisorError::NativeSlotNotQualified,
                "native single-slot configuration is not qualified".into(),
            ),
            (SupervisorError::BackendAbsent, "backend is absent".into()),
            (
                SupervisorError::BackendPortAbsent,
                "backend port is absent".into(),
            ),
            (
                SupervisorError::IdleProbe(HttpError::Timeout),
                "request deadline exceeded".into(),
            ),
            (
                SupervisorError::NativeSlotsNotProven,
                "native runtime does not prove exactly one slot".into(),
            ),
            (
                SupervisorError::NativeSlotBusy,
                "native slot 0 is busy or unknown".into(),
            ),
            (
                SupervisorError::NativeIdleUnconfirmed,
                "native inference idle could not be confirmed; context stays loaded".into(),
            ),
            (
                SupervisorError::ArchiveDirectoryChanged,
                "conversation cache directory changed; existing archive must remain accounted for"
                    .into(),
            ),
            (
                SupervisorError::ArchiveUninitialised,
                "conversation archive is not initialised".into(),
            ),
            (
                SupervisorError::NativeExporterMissing,
                "native exporter is missing".into(),
            ),
            (
                SupervisorError::NativeSlotNoIdentity,
                "native slot has no tracked restart-safe prompt identity; context stays loaded until a validated generation request"
                    .into(),
            ),
            (
                SupervisorError::ActiveProfileUnavailable,
                "active launch profile unavailable".into(),
            ),
            (
                SupervisorError::ModelProfileUnavailable,
                "model profile unavailable".into(),
            ),
            (
                SupervisorError::PreflightBlocked {
                    model: "alpha".into(),
                    weights_mib: 100_000,
                    machine_mib: 92_000,
                    facts: Box::new(block_facts()),
                },
                "model alpha cannot fit: its weights alone are 100000 MiB and the machine has 92000 MiB of VRAM and RAM together; send \"override\": true (ib switch --override) to start it anyway"
                    .into(),
            ),
            (
                SupervisorError::Cache(CacheError::Archive(
                    crate::prompt_cache::ConversationArchiveError::SizeOverflow,
                )),
                "cache size overflow".into(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    /// The position of a variant in the declaration of [`SupervisorError`]. The `match` has no
    /// wildcard: a new variant does not compile here until it is given a number, and the test
    /// below insists that every number has a row.
    fn ordinal(error: &SupervisorError) -> usize {
        use SupervisorError as E;
        match error {
            E::ShuttingDown => 0,
            E::GpuLent { .. } => 1,
            E::PrimaryLifecycleReserved => 2,
            E::StaleContextProbeLease => 3,
            E::Launch(_) => 4,
            E::Mode(_) => 5,
            E::ModeNeedsRunningModel => 6,
            E::ModelNotConfigured { .. } => 7,
            E::ModeBackendUnsupported { .. } => 8,
            E::ModeModelUnsupported { .. } => 9,
            E::StagedReleaseUnconfirmed { .. } => 10,
            E::Gateway(_) => 11,
            E::PortUnavailable { .. } => 12,
            E::PerformanceHoldRequired => 13,
            E::ProcessGenerationExhausted => 14,
            E::Cache(_) => 15,
            E::Credential(_) => 16,
            E::Spawn { .. } => 17,
            E::StopFailed(_) => 18,
            E::CacheRestoreUnfinished => 19,
            E::StagedStopUnconfirmed => 20,
            E::FallbackFailed { .. } => 21,
            E::CrashMetadata(_) => 22,
            E::CrashBundle { .. } => 23,
            E::HibernationNotConfigured => 24,
            E::Policy(_) => 25,
            E::SleepingTargetLost => 26,
            E::NativeSlotNotQualified => 27,
            E::BackendAbsent => 28,
            E::BackendPortAbsent => 29,
            E::IdleProbe(_) => 30,
            E::IdleProbeJson(_) => 31,
            E::NativeSlotsNotProven => 32,
            E::NativeSlotBusy => 33,
            E::NativeIdleUnconfirmed => 34,
            E::ArchiveDirectoryChanged => 35,
            E::ArchiveUninitialised => 36,
            E::NativeExporterMissing => 37,
            E::NativeSlotNoIdentity => 38,
            E::ActiveProfileUnavailable => 39,
            E::ModelProfileUnavailable => 40,
            E::PreflightBlocked { .. } => 41,
            E::CredentialBeforeStop(_) => 42,
            E::ModelLoadingPaused => 43,
        }
    }

    const VARIANTS: usize = 44;

    /// One row per variant: what the routes answered before the type existed, by category.
    /// Validation is `400`, a refusal that the operation's state causes is `409`, the stop of the
    /// outgoing model is `500`, a daemon that is going away is `503`, and anything the launch
    /// itself ran into is `502`.
    #[test]
    fn each_error_converts_into_the_control_category_the_route_always_answered_with() {
        use SupervisorError as E;
        let io = || io::Error::other("denied");
        let json = || serde_json::from_str::<serde_json::Value>("{").unwrap_err();
        let cases: Vec<(SupervisorError, u16)> = vec![
            (E::ShuttingDown, 503),
            (
                E::GpuLent {
                    holder: "a game".into(),
                },
                409,
            ),
            (E::PrimaryLifecycleReserved, 409),
            (E::StaleContextProbeLease, 409),
            (
                E::Launch(LaunchError::UnknownPreset {
                    preset: "nope".into(),
                }),
                400,
            ),
            (E::Mode(ModeError::NoParams), 400),
            (E::ModeNeedsRunningModel, 400),
            (
                E::ModelNotConfigured {
                    model: "alpha".into(),
                },
                400,
            ),
            (
                E::ModeBackendUnsupported {
                    backend: "vllm",
                    model: "alpha".into(),
                },
                400,
            ),
            (
                E::ModeModelUnsupported {
                    model: "alpha".into(),
                },
                400,
            ),
            (
                E::StagedReleaseUnconfirmed {
                    reason: UnconfirmedRelease::NoGpuBaseline,
                },
                409,
            ),
            (E::Gateway(ListenError::PortCollision), 409),
            (
                E::PortUnavailable {
                    model: "alpha".into(),
                    port: Port::from(8081),
                    source: io(),
                },
                409,
            ),
            (E::PerformanceHoldRequired, 409),
            (E::ProcessGenerationExhausted, 409),
            (
                E::PreflightBlocked {
                    model: "alpha".into(),
                    weights_mib: 100_000,
                    machine_mib: 92_000,
                    facts: Box::new(block_facts()),
                },
                409,
            ),
            (
                E::Cache(CacheError::Archive(
                    crate::prompt_cache::ConversationArchiveError::SizeOverflow,
                )),
                502,
            ),
            (E::Credential(CredentialError::EmptyValue), 502),
            (E::CredentialBeforeStop(CredentialError::EmptyValue), 502),
            (E::ModelLoadingPaused, 409),
            (
                E::Spawn {
                    program: "/opt/serve".into(),
                    source: io(),
                },
                502,
            ),
            (E::StopFailed(Box::new(E::CacheRestoreUnfinished)), 500),
            (E::CacheRestoreUnfinished, 502),
            (E::StagedStopUnconfirmed, 502),
            (
                E::FallbackFailed {
                    error: Box::new(E::ShuttingDown),
                    fallback: Box::new(E::ModeNeedsRunningModel),
                },
                502,
            ),
            (E::CrashMetadata(json()), 502),
            (
                E::CrashBundle {
                    dir: "/logs/crashes/1".into(),
                    source: io(),
                },
                502,
            ),
            (E::HibernationNotConfigured, 502),
            (
                E::Policy(crate::hibernation_policy::PolicyError::Contexts),
                400,
            ),
            (E::SleepingTargetLost, 502),
            (E::NativeSlotNotQualified, 502),
            (E::BackendAbsent, 502),
            (E::BackendPortAbsent, 502),
            (E::IdleProbe(HttpError::Timeout), 502),
            (E::IdleProbeJson(json()), 502),
            (E::NativeSlotsNotProven, 502),
            (E::NativeSlotBusy, 502),
            (E::NativeIdleUnconfirmed, 502),
            (E::ArchiveDirectoryChanged, 502),
            (E::ArchiveUninitialised, 502),
            (E::NativeExporterMissing, 502),
            (E::NativeSlotNoIdentity, 502),
            (E::ActiveProfileUnavailable, 502),
            (E::ModelProfileUnavailable, 502),
        ];
        let mut listed = [0_usize; VARIANTS];
        for (error, _) in &cases {
            listed[ordinal(error)] += 1;
        }
        assert_eq!(listed, [1; VARIANTS], "every variant has exactly one row");
        for (error, status) in cases {
            let position = ordinal(&error);
            let text = error.to_string();
            let control = ControlError::from(error);
            assert_eq!(
                (control.status(), control.to_string()),
                (status, text),
                "variant number {position}"
            );
        }
    }
}
