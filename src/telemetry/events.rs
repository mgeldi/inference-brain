//! The words of the event log: what kind of thing happened and how serious it was.
//!
//! `/events` carries `kind` and `severity` as these words. A producer names a variant, so a typo is
//! a compile error and not a new kind of event; a reader that classifies events (the cockpit, `ib
//! health`) matches the same variants. `FromStr` is for the readers of a daemon's JSON, where a
//! word this build does not know stays a word and is not an error to the document.

use std::fmt;
use std::str::FromStr;

/// How serious an event is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EventSeverity {
    Info,
    Warn,
    Error,
}

impl EventSeverity {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

impl fmt::Display for EventSeverity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A severity word this build does not know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnknownEventWord;

impl FromStr for EventSeverity {
    type Err = UnknownEventWord;

    fn from_str(word: &str) -> Result<Self, Self::Err> {
        match word {
            "info" => Ok(Self::Info),
            // Older daemons and other writers say "warning".
            "warn" | "warning" => Ok(Self::Warn),
            "error" => Ok(Self::Error),
            _ => Err(UnknownEventWord),
        }
    }
}

macro_rules! event_kinds {
    ($($(#[$meta:meta])* $variant:ident = $word:literal,)+) => {
        /// What happened: the `kind` of an event, and the word `/status` calls its `last_event`.
        /// Every word the daemon names an event by.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub(crate) enum EventKind {
            $($(#[$meta])* $variant,)+
        }

        impl EventKind {
            /// Every kind, in the order they are listed here.
            #[cfg(test)]
            pub(crate) const ALL: &'static [Self] = &[$(Self::$variant,)+];

            pub(crate) const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $word,)+
                }
            }
        }

        impl FromStr for EventKind {
            type Err = UnknownEventWord;

            fn from_str(word: &str) -> Result<Self, Self::Err> {
                match word {
                    $($word => Ok(Self::$variant),)+
                    _ => Err(UnknownEventWord),
                }
            }
        }
    };
}

event_kinds! {
    // ---- starting and switching a model (also the `event` a launch is asked for)
    Started = "started",
    DefaultStarted = "default_started",
    LastModelStarted = "last_model_started",
    Switched = "switched",
    Restarted = "restarted",
    ModeChanged = "mode_changed",
    Recovered = "recovered",
    FallbackStarted = "fallback_started",
    FallbackAfterFailure = "fallback_after_failure",
    FallbackStartedAfterUnexpectedExit = "fallback_started_after_unexpected_exit",
    ContextProbeRestored = "context_probe_restored",
    HibernationWake = "hibernation_wake",
    PreStartHook = "pre_start_hook",
    PreStartHookFailed = "pre_start_hook_failed",
    PreflightWarning = "preflight_warning",
    OomScoreAdjFailed = "oom_score_adj_failed",
    BackendScoped = "backend_scoped",
    BackendScopeUnavailable = "backend_scope_unavailable",
    /// A Strata launch whose row names an `--mtp` folder that is not complete: the folder is left
    /// off the line and the model runs without its draft layers, slower (`backends::strata_mtp`).
    /// A warning, once per run for each model, folder and problem.
    DraftLayersUnavailable = "draft_layers_unavailable",
    // ---- the daemon's life (the `last_event` of `/status` also says these)
    Initialized = "initialized",
    ShutdownRequested = "shutdown_requested",
    Shutdown = "shutdown",
    ContextProbeStarted = "context_probe_started",
    // ---- the model's life
    ModelStarted = "model_started",
    ModelStopped = "model_stopped",
    ModelUnloaded = "model_unloaded",
    ModelHibernated = "model_hibernated",
    ModelExitedUnexpected = "model_exited_unexpected",
    ModelStayedStoppedAfterUnexpectedExit = "model_stayed_stopped_after_unexpected_exit",
    FallbackRecoveryBackoff = "fallback_recovery_backoff",
    SwitchFailedFallback = "switch_failed_fallback",
    ModelStartRefused = "model_start_refused",
    FallbackStartedAfterStop = "fallback_started_after_stop",
    FallbackAfterUnexpectedExitFailed = "fallback_after_unexpected_exit_failed",
    DaemonStartedIdle = "daemon_started_idle",
    ShutdownStopFailed = "shutdown_stop_failed",
    BackendShutdown = "backend_shutdown",
    // ---- readiness
    StartupMarker = "startup_marker",
    BackendReady = "backend_ready",
    BackendUnavailable = "backend_unavailable",
    ReadinessTimeout = "readiness_timeout",
    // ---- the approval sidecar
    ApprovalStarted = "approval_started",
    ApprovalRestarted = "approval_restarted",
    ApprovalStopped = "approval_stopped",
    ApprovalStopFailed = "approval_stop_failed",
    ApprovalStartFailed = "approval_start_failed",
    ApprovalExitedUnexpected = "approval_exited_unexpected",
    // ---- GPU leases
    GpuLeaseAcquired = "gpu_lease_acquired",
    GpuLeaseReleased = "gpu_lease_released",
    GpuLeaseRevoked = "gpu_lease_revoked",
    GpuMemoryReleased = "gpu_memory_released",
    GpuMemoryReleaseTimeout = "gpu_memory_release_timeout",
    GpuMemoryReleaseUnknown = "gpu_memory_release_unknown",
    LeaseHolderGone = "lease_holder_gone",
    LeaseResumed = "lease_resumed",
    LeaseResumeCancelled = "lease_resume_cancelled",
    LeaseResumeFailed = "lease_resume_failed",
    LeaseResumeGaveUp = "lease_resume_gave_up",
    // ---- caches
    PromptCacheSaved = "prompt_cache_saved",
    PromptCacheStaged = "prompt_cache_staged",
    PromptCacheRestored = "prompt_cache_restored",
    PromptCacheUnavailable = "prompt_cache_unavailable",
    PromptCacheWritebackUnavailable = "prompt_cache_writeback_unavailable",
    PromptCacheReleaseUnconfirmed = "prompt_cache_release_unconfirmed",
    PromptCacheReleaseReconfirmed = "prompt_cache_release_reconfirmed",
    ConversationPrepared = "conversation_prepared",
    ConversationCaptured = "conversation_captured",
    ConversationCaptureUnrecorded = "conversation_capture_unrecorded",
    ConversationLegacyImport = "conversation_legacy_import",
    HibernationBlocked = "hibernation_blocked",
    /// The hibernation preferences of an earlier build were moved to where the file lives now, or
    /// could not be.
    HibernationPolicyMoved = "hibernation_policy_moved",
    // ---- telemetry, history and crash bundles
    ModelTelemetryUnavailable = "model_telemetry_unavailable",
    ModelHistoryUnavailable = "model_history_unavailable",
    CrashLogWritten = "crash_log_written",
    CrashLogWriteFailed = "crash_log_write_failed",
    CrashBundleStagingSwept = "crash_bundle_staging_swept",
    CrashBundleSweepFailed = "crash_bundle_sweep_failed",
    // ---- the host and the files beside the daemon
    HostPerformanceLost = "host_performance_lost",
    HostPerformanceRestored = "host_performance_restored",
    LastModelWriteFailed = "last_model_write_failed",
    LastModelRemoveFailed = "last_model_remove_failed",
    // ---- the energy ledger (said once per daemon run, or once per file)
    /// The wall clock reads more than 48 hours after the newest energy data the ledger has, so
    /// it does not drive retention and roll-up until it agrees with the data again.
    EnergyClockAhead = "energy_clock_ahead",
    /// A past day's energy file is unreadable or has rows that failed their checks; the day, or
    /// those rows, show as not measured.
    EnergyHistoryDamaged = "energy_history_damaged",
    /// A day file of the energy ledger is dated more than a day after the clock: kept where it
    /// is, and neither trimmed nor taken as the newest data.
    EnergyFileAhead = "energy_file_ahead",
    // ---- the control plane and the gateway
    LifecycleWorkerPanic = "lifecycle_worker_panic",
    GatewayListenerRespawned = "gateway_listener_respawned",
    GatewayAcceptError = "gateway_accept_error",
    GatewayConnectionRefused = "gateway_connection_refused",
    GatewayClientDisconnected = "gateway_client_disconnected",
    GatewayBodyBudgetFull = "gateway_body_budget_full",
    GatewayLoadingPaused = "gateway_loading_paused",
    GatewayRequestRouted = "gateway_request_routed",
    /// The slot ledger of an endpoint, stated once per launch: the capacity it admits, and the
    /// shape the row derived (R-9). A pool's quota is the gateway's own standing, and this
    /// is the row that says so.
    GatewaySlotsAdmitted = "gateway_slots_admitted",
    GatewaySwitched = "gateway_switched",
    GatewaySwitchFailed = "gateway_switch_failed",
    /// A request of the public port came with no bearer token, or not this port's (R-8).
    /// Throttled by the notices gate: a client that can reach the port can cause these.
    GatewayAuthRejected = "gateway_auth_rejected",
    /// A request came with a `Host` or an `Origin` that names no address of the port (
    /// BC-11): the shape of a DNS-rebinding attempt. Throttled like the token refusals.
    GatewayHostForbidden = "gateway_host_forbidden",
    /// A request carried a picture to a model that runs without a picture reader, and the port
    /// refused it (400 `vision_unavailable`). The event names the model; a client that can reach
    /// the port can cause these, so it is throttled like the token refusals.
    GatewayImageRefused = "gateway_image_refused",
    /// A request of the public port met a port that holds no token to check it against, because
    /// the keyring could not be read when the daemon started: every request is turned
    /// away, and this says so, throttled like the token refusals. Its own kind, so that a window
    /// can word it apart from a client that sent no valid key.
    GatewayTokenUnavailable = "gateway_token_unavailable",
    /// The gateway's bearer token and the keyring: stored on a genuine first start, and — for a
    /// keyring that could not be read, or that refused the store — one `Error` event that says the
    /// port answers 503 `gateway_token_unavailable` to every request (no token is drawn
    /// on a read error, and none is kept in memory when the store failed). The event names the
    /// keyring and the credential, **never** the value.
    GatewayTokenKeyring = "gateway_token_keyring",
}

impl fmt::Display for EventKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
