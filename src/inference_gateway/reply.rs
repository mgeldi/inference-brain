//! The answers the gateway gives itself, in the shape every one of them has: a JSON body
//! `{"error":{"message":"..","type":"inference_gateway","code":".."}}`, and a `Retry-After` when
//! asking again later can help.
//!
//! A refusal that comes from a backend is the backend's own and passes through untouched; these
//! are the refusals of the gateway, so a client can tell them apart by `type`, and act on the
//! `code` (`crate::protocol::gateway`, whose words are the written spec in `docs/control-api.md`).
//! The `code` is the key the port gained beside them: `message` and `type` are the keys this
//! shape has always
//! had, and a refusal that cannot be answered by reading the launch's state keeps the word of its
//! own failure. A refusal that *is* a state of the launch is named from the **reason the refusal
//! carries** — a fenced switch, a lease, a shutdown, a stop — and from the gate's phase
//! only for free text, because the refusal was decided under one look at the gate and a second
//! look at a state that has moved on cannot decide the code and the `Retry-After` of the first:
//! the fence of a switch puts the endpoint in the `Stopped` phase and must not answer
//! `stopped_by_user`. The `Retry-After` of 30 s goes with the two states that end by themselves,
//! the lease and the switch; the dwell and the backoff name their own seconds; a stop names no
//! time, and the hibernation keys of the 503 that carries `status`/`ready`/`hibernation` — the
//! one answer that *is* a look at the gate — do not move.
//! A capacity that is soon free — the bodies held, the connections open, the slots
//! running — names one second: BC-10 adds the slot ledger's `slots_full` to that family,
//! and its `Retry-After: 1` is the same hint, not a new one.
//!
//! The reads a gateway answers itself, while its model is not loaded, are here too: its health,
//! from the gate. Its model list is not: `GET /v1/models` is answered from the routing view in
//! every phase, `Loaded` included, by `model_list`, and the 404 beside a refused name is answered
//! with the same rows.

use super::ProxyBody;
use super::error::GatewayError;
use super::limits::{CAPACITY_RETRY_AFTER_SECS, LEASE_RETRY_AFTER_SECS, SWITCH_RETRY_AFTER_SECS};
use crate::hibernation::{AdmissionError, BlockReason, Hibernation, Phase};
use crate::protocol::gateway::GatewayCode;
use crate::protocol::routing::PublicModelRow;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::header::{CONNECTION, CONTENT_TYPE, HeaderValue, RETRY_AFTER, WWW_AUTHENTICATE};
use hyper::{Method, Response, StatusCode};

/// The `type` of every error the gateway answers with.
pub(super) const ERROR_TYPE: &str = "inference_gateway";

/// The `error` object of a reply: the sentence for a person, the `type` that says whose answer it
/// is, and the `code` a client acts on.
pub(super) fn error_object(code: GatewayCode, message: &str) -> serde_json::Value {
    serde_json::json!({"message": message, "type": ERROR_TYPE, "code": code.as_str()})
}

/// A JSON answer with `status`. A status that is not one (the callers pass fixed numbers) is a 500
/// and not a panic.
pub(super) fn reply(status: u16, value: &serde_json::Value) -> Response<ProxyBody> {
    let body = Full::new(Bytes::from(value.to_string()))
        .map_err(|never| match never {})
        .boxed_unsync();
    let mut response = Response::new(body);
    *response.status_mut() =
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

/// `response` asking the client to try again in `seconds`.
pub(super) fn retry_after(mut response: Response<ProxyBody>, seconds: u32) -> Response<ProxyBody> {
    response
        .headers_mut()
        .insert(RETRY_AFTER, HeaderValue::from(seconds));
    response
}

/// The answer to a request the gateway refused or could not serve.
pub(super) fn error_reply(error: &GatewayError, admission: &Hibernation) -> Response<ProxyBody> {
    let response = reply(
        error.status(),
        &serde_json::json!({"error": error_object(code_of(error, admission), &error.to_string())}),
    );
    let response = match error {
        // A 401 without the challenge is a 401 no client can answer: the scheme is `Bearer`,
        // and nothing of the token rides the header.
        GatewayError::NotAuthorised => with_close_after_refusal(with_bearer_challenge(response)),
        // The other two refusals of the head, answered before a byte of the body was
        // read: M-13 says so **in the answer**, and not only in hyper's drain-or-close
        // behaviour. A client that pipelined a second request behind a body this port never read
        // must find the connection ended, whichever way its HTTP framing was built.
        GatewayError::HostForbidden | GatewayError::GatewayTokenUnavailable => {
            with_close_after_refusal(response)
        }
        _ => response,
    };
    match retry_hint(error, admission) {
        Some(seconds) => retry_after(response, seconds),
        None => response,
    }
}

/// `response` with the bearer challenge.
fn with_bearer_challenge(mut response: Response<ProxyBody>) -> Response<ProxyBody> {
    response
        .headers_mut()
        .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    response
}

/// `response` that ends the connection: the refusals of the head answer without reading the
/// body, so what follows on that socket is not this port's to parse.
fn with_close_after_refusal(mut response: Response<ProxyBody>) -> Response<ProxyBody> {
    response
        .headers_mut()
        .insert(CONNECTION, HeaderValue::from_static("close"));
    response
}

/// The word a client acts on: the failure's own, and for the refusals that are a state of the
/// launch, the word that state has. A stop and a lease are the two a client tells apart here
/// one is not cured by asking again, the other is.
fn code_of(error: &GatewayError, admission: &Hibernation) -> GatewayCode {
    match error {
        GatewayError::Admission(error) => admission_code(error, admission),
        other => other.code(),
    }
}

/// The word of an admission refusal. The refusals that are a state of the launch are named by
/// the **reason the refusal carries**: a switch in progress is not a stop, a lease
/// is not a shutdown, and the phase the fence puts the endpoint in — `Stopped` — is no word for
/// a switch. The refusal was decided under one lock on the gate; reading the gate again to
/// decide the code could answer a moved-on state, so the code comes from what the refusal
/// states, and the phase is the fallback only for free text the gate records as `Other`. The
/// rest of the refusals say what happened to this request — its authority ended, the model it
/// was admitted to is gone, the endpoint has no model — and they keep their own word: an answer
/// written a moment after the lifecycle moved must not borrow a state the daemon happens to be
/// in then, which is how a cancelled request came to read as a model that was never loaded.
fn admission_code(error: &AdmissionError, admission: &Hibernation) -> GatewayCode {
    match error {
        AdmissionError::Stopped => GatewayCode::StoppedByUser,
        AdmissionError::LoadingPaused => GatewayCode::ModelLoadingPaused,
        AdmissionError::Blocked(reason) => match reason {
            BlockReason::Switching { .. } => GatewayCode::ModelSwitching,
            BlockReason::GpuLeaseActive => GatewayCode::GpuLeaseActive,
            BlockReason::ShuttingDown => GatewayCode::ShuttingDown,
            BlockReason::ManuallyUnloaded | BlockReason::ManualUnloadReserved => {
                GatewayCode::StoppedByUser
            }
            BlockReason::StartupFailed => GatewayCode::ModelUnavailable,
            BlockReason::Other(_) => phase_code(admission.phase()),
        },
        AdmissionError::NoModelOnEndpoint => GatewayCode::ModelNotLoaded,
        AdmissionError::AuthorityChangedWhileWaiting | AdmissionError::CancelledByAuthority => {
            GatewayCode::StaleAuthority
        }
        AdmissionError::SelectedModelGone => GatewayCode::ModelUnavailable,
    }
}

/// The code of the state the gate is in, read from the gate: for the 503 that carries
/// `status`/`ready`/`hibernation`, which *is* a look at the gate. The reason first, the phase
/// as the fallback.
fn reason_code(admission: &Hibernation) -> GatewayCode {
    match admission.blocked_reason() {
        Some(BlockReason::Switching { .. }) => GatewayCode::ModelSwitching,
        Some(BlockReason::GpuLeaseActive) => GatewayCode::GpuLeaseActive,
        Some(BlockReason::ShuttingDown) => GatewayCode::ShuttingDown,
        Some(BlockReason::ManuallyUnloaded) | Some(BlockReason::ManualUnloadReserved) => {
            GatewayCode::StoppedByUser
        }
        _ => phase_code(admission.phase()),
    }
}

/// The code of a launch that is not serving: what the phase says it is.
fn phase_code(phase: Phase) -> GatewayCode {
    match phase {
        Phase::Stopped => GatewayCode::StoppedByUser,
        Phase::Leased => GatewayCode::GpuLeaseActive,
        Phase::Shutdown => GatewayCode::ShuttingDown,
        Phase::Unavailable => GatewayCode::ModelUnavailable,
        _ => GatewayCode::ModelNotLoaded,
    }
}

/// How long to ask the client to wait, for the refusals that time cures: a body that did not fit
/// the budget or the share of its address, which are soon free, a request the slot ledger has no
/// place left in its line for, which is soon free too, a refusal while a GPU lease is active, and
/// a refusal for the length of a switch, a dwell or a backoff — the last two name their own
/// seconds.
fn retry_hint(error: &GatewayError, admission: &Hibernation) -> Option<u32> {
    match error {
        GatewayError::BodyBufferFull
        | GatewayError::BodyShareFull
        | GatewayError::SlotsFull { .. } => Some(CAPACITY_RETRY_AFTER_SECS),
        GatewayError::ModelSwitching { .. } => Some(SWITCH_RETRY_AFTER_SECS),
        GatewayError::SwitchDwell { secs, .. } | GatewayError::SwitchBackoff { secs, .. } => {
            Some(*secs)
        }
        GatewayError::SwitchRateLimited { secs, .. } => Some(*secs),
        GatewayError::SwitchRefused(refusal) => refusal.retry_after.or(match refusal.code {
            GatewayCode::ModelSwitching => Some(SWITCH_RETRY_AFTER_SECS),
            GatewayCode::GpuLeaseActive => Some(LEASE_RETRY_AFTER_SECS),
            _ => None,
        }),
        other => lease_or_switch_retry(other, admission),
    }
}

/// The wait to ask for while the card is not the model's to serve: a GPU lease owns it, and the
/// lease ends; a routed switch fences the endpoint, and the fence ends with the launch. A
/// refusal carries its reason, and the wait is read from what it carries — the two
/// states that end by themselves name the half minute. A stop is not one of them: the model is
/// coming back when the operator says so, and this answers nothing about a time to wait (pinned
/// by `a_refusal_after_a_stop_does_not_promise_that_asking_again_helps` and
/// `a_stop_answers_stopped_by_user_without_retry_after`).
fn lease_or_switch_retry(error: &GatewayError, admission: &Hibernation) -> Option<u32> {
    match error {
        GatewayError::Admission(AdmissionError::Blocked(reason)) => match reason {
            BlockReason::GpuLeaseActive => Some(LEASE_RETRY_AFTER_SECS),
            BlockReason::Switching { .. } => Some(SWITCH_RETRY_AFTER_SECS),
            BlockReason::Other(_) | BlockReason::StartupFailed => state_retry(admission),
            BlockReason::ManuallyUnloaded
            | BlockReason::ManualUnloadReserved
            | BlockReason::ShuttingDown => None,
        },
        GatewayError::Admission(AdmissionError::LoadingPaused) => None,
        GatewayError::Admission(_) | GatewayError::SlotMutationNeedsLoaded => {
            state_retry(admission)
        }
        _ => None,
    }
}

/// The `Retry-After` of a 503 that names the state of the launch, read from the gate: a lease,
/// and a switch, are states that end by themselves; a stop is not, and a state with no reason
/// to it says nothing about when.
fn state_retry(admission: &Hibernation) -> Option<u32> {
    if admission.phase() == Phase::Leased {
        return Some(LEASE_RETRY_AFTER_SECS);
    }
    matches!(
        admission.blocked_reason(),
        Some(BlockReason::Switching { .. })
    )
    .then_some(SWITCH_RETRY_AFTER_SECS)
}

/// The 404 for a name the public port does not have, in the table of the model a request
/// shape, with the `model_not_found` code, and the public rows of the models a client can name
/// under `data` (the key `GET /v1/models` answers with, so a client that reads the list it is
/// given needs no new rule). The rows are the allowlisted ones, derived from the routing view by
/// [`super::model_list::rows`]: `id`, `object`, `created`, `owned_by`, `model_key`,
/// `context_window`, `aliases`, `roles`, `parallel_slots`, `slot_context`, `effective_slots`,
/// `slot_policy`, the derived `worker_pool` and the derived `slot_admission` — and no key that
/// names a file, a path, a program, a hint, a history or a remote reference.
/// The port's own subtree under the list answers with this same 404: the document of a name the
/// view has no row for, and every request of a path below `/v1/models/`, whatever its method
/// (`model_list::document`).
pub(super) fn model_not_found_reply(name: &str, rows: &[PublicModelRow]) -> Response<ProxyBody> {
    let refused = GatewayError::ModelNotFound {
        name: name.to_owned(),
    };
    reply(
        404,
        &serde_json::json!({
            "error": error_object(GatewayCode::ModelNotFound, &refused.to_string()),
            "data": rows,
        }),
    )
}

/// The 409 for a role whose mode the model it names cannot apply (R-7): the routing table's own
/// answer, written before the endpoint is fenced and before the lifecycle host is asked. The
/// sentence is the shared one of the failure [`GatewayError::ModeNotApplied`], so the port's table
/// and a host that reaches the same rule in a launch step answer a client with the same words, and
/// both name the catalog's model and mode — never the text the client sent.
pub(super) fn mode_not_applied_reply(model: &str, mode: &str) -> Response<ProxyBody> {
    let refused = GatewayError::ModeNotApplied {
        model: model.to_owned(),
        mode: mode.to_owned(),
        // The table decided this one itself: no host sentence stands behind it.
        cause: String::new(),
    };
    reply(
        409,
        &serde_json::json!({"error": error_object(GatewayCode::ModeNotApplied, &refused.to_string())}),
    )
}

/// The 503 for a request that cannot wait for a model, when none is loading or about to. The
/// hibernation state rides along: it says why, and what the daemon is doing about it. `status`
/// and `ready` are the keys this answer has always had, which probes of the port read as they
/// read them in the answer of `/health`; they stay beside the `error` that the others have. The
/// `code` is the reason-driven word, the same one the inference route answers with: a port whose
/// model is switching answers `model_switching` and the 30 s, and a stopped one answers
/// `stopped_by_user` and no time to wait.
pub(super) fn unavailable_reply(admission: &Hibernation) -> Option<Response<ProxyBody>> {
    let phase = admission.phase();
    if matches!(phase, Phase::Loaded | Phase::Loading | Phase::Waking) {
        return None;
    }
    let state = admission.status().state;
    let response = reply(
        503,
        &serde_json::json!({
            "error": error_object(reason_code(admission), &format!("the model is not loaded ({state})")),
            "status": "unavailable",
            "ready": false,
            "hibernation": admission.snapshot(),
        }),
    );
    Some(match state_retry(admission) {
        Some(seconds) => retry_after(response, seconds),
        None => response,
    })
}

/// What the gateway answers itself to a read while the model is not loaded: its health, from the
/// gate. The model list is **not** here — `GET /v1/models` is the gateway's own answer in every
/// phase, loaded included, and lives in `model_list`.
pub(super) fn unloaded_reply(
    method: &Method,
    path: &str,
    admission: &Hibernation,
) -> Option<Response<ProxyBody>> {
    if method != Method::GET || admission.phase() == Phase::Loaded {
        return None;
    }
    match path {
        "/health" => Some(reply(
            200,
            &serde_json::json!({"status":"ok","loaded":false,"ready":false,"can_wake":admission.phase()==Phase::Sleeping,"hibernation":admission.snapshot()}),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_keeps_its_status_and_an_impossible_one_becomes_a_500() {
        let ok = reply(503, &serde_json::json!({"error": "busy"}));
        assert_eq!(ok.status(), 503);
        assert_eq!(ok.headers()["content-type"], "application/json");

        assert_eq!(reply(0, &serde_json::json!({})).status(), 500);
    }

    #[test]
    fn retry_after_is_a_whole_number_of_seconds() {
        let response = retry_after(reply(503, &serde_json::json!({})), 30);
        assert_eq!(response.headers()["retry-after"], "30");
    }

    /// The shape of a refusal: `message` and `type` first, as they have always been, and the
    /// additive `code` beside them.
    #[test]
    fn an_error_object_carries_its_code_beside_its_message_and_type() {
        let object = error_object(GatewayCode::ModelNotFound, "gamma is not one of them");
        assert_eq!(object["message"], "gamma is not one of them");
        assert_eq!(object["type"], ERROR_TYPE);
        assert_eq!(object["code"], "model_not_found");
    }

    /// A stop is not a lease: the words differ, and only the lease says when to ask again.
    #[test]
    fn a_stop_and_a_lease_are_told_apart_by_their_code_and_their_wait() {
        let stopped = Hibernation::new(crate::hibernation_policy::HibernationPolicy::default());
        stopped.block(
            Phase::Stopped,
            crate::hibernation::BlockReason::ShuttingDown,
            true,
        );
        let error = GatewayError::Admission(AdmissionError::Stopped);
        let answer = error_reply(&error, &stopped);
        assert_eq!(answer.status(), 503);
        assert!(
            answer.headers().get(RETRY_AFTER).is_none(),
            "a stop waits for nothing"
        );

        let leased = Hibernation::new(crate::hibernation_policy::HibernationPolicy::default());
        leased.block(
            Phase::Leased,
            crate::hibernation::BlockReason::GpuLeaseActive,
            false,
        );
        let leased_refusal = GatewayError::Admission(AdmissionError::Blocked(
            crate::hibernation::BlockReason::GpuLeaseActive,
        ));
        let answer = error_reply(&leased_refusal, &leased);
        assert_eq!(answer.headers()["retry-after"], "30");
        assert_eq!(
            code_of(&leased_refusal, &leased),
            GatewayCode::GpuLeaseActive,
            "the lease is the word a client acts on"
        );
        assert_eq!(code_of(&error, &stopped), GatewayCode::StoppedByUser);
        assert_eq!(
            code_of(&GatewayError::QueueTimedOut, &leased),
            GatewayCode::QueueTimeout,
            "a timeout keeps its own word under any phase"
        );
    }

    /// A request the lifecycle cancelled is answered by what happened to it, not by the phase the
    /// daemon is in when the answer is written: the model was loaded the whole time, and the
    /// request lost its authority.
    #[test]
    fn a_cancelled_request_does_not_say_the_model_is_not_loaded() {
        let loaded = Hibernation::new(crate::hibernation_policy::HibernationPolicy::default());
        loaded.loaded(crate::hibernation::RememberedTarget {
            command: crate::launch::LaunchCommand {
                program: "/bin/true".into(),
                args: vec![],
                env: vec![],
                model_key: "fixture".into(),
                port: crate::units::Port::from(8081),
                backend: crate::backend_kind::BackendKind::LlamaCpp,
                backend_label: "fixture".into(),
            },
            preset: "exact".into(),
            mode: None,
            public_port: crate::units::Port::from(8081),
            restore_mode: crate::hibernation::RestoreMode::ColdReload,
        });
        assert_eq!(loaded.phase(), Phase::Loaded);

        for (error, code) in [
            (
                AdmissionError::CancelledByAuthority,
                GatewayCode::StaleAuthority,
            ),
            (
                AdmissionError::AuthorityChangedWhileWaiting,
                GatewayCode::StaleAuthority,
            ),
            (
                AdmissionError::SelectedModelGone,
                GatewayCode::ModelUnavailable,
            ),
            (
                AdmissionError::NoModelOnEndpoint,
                GatewayCode::ModelNotLoaded,
            ),
        ] {
            let refused = GatewayError::Admission(error);
            assert_eq!(
                code_of(&refused, &loaded),
                code,
                "the refusal keeps its own word, not the phase of a loaded model"
            );
            assert_eq!(code_of(&refused, &loaded), code);
        }
    }

    /// The code and the `Retry-After` of an admission refusal are read from the
    /// reason the refusal carries, not from a second look at the gate. The gate here is a plain
    /// stopped one with no reason recorded at all — the fence is in the refusal, and the answer
    /// is the fence's word.
    #[test]
    fn a_switching_fence_is_answered_with_the_switching_word_and_the_thirty_seconds() {
        let gate = Hibernation::new(crate::hibernation_policy::HibernationPolicy::default());
        let refusal = AdmissionError::Blocked(BlockReason::Switching {
            model: "beta".into(),
        });
        let error = GatewayError::Admission(refusal);

        assert_eq!(
            code_of(&error, &gate),
            GatewayCode::ModelSwitching,
            "a switch in progress is not the stopped phase the fence puts the endpoint in"
        );
        let answer = error_reply(&error, &gate);
        assert_eq!(answer.status(), 503);
        assert_eq!(answer.headers()[RETRY_AFTER], "30");

        // A lease refusal carries its own reason and keeps its 30 s; a stop carries its own and
        // names no time.
        let leased = GatewayError::Admission(AdmissionError::Blocked(BlockReason::GpuLeaseActive));
        assert_eq!(code_of(&leased, &gate), GatewayCode::GpuLeaseActive);
        assert_eq!(error_reply(&leased, &gate).headers()[RETRY_AFTER], "30");
        let stopped =
            GatewayError::Admission(AdmissionError::Blocked(BlockReason::ManuallyUnloaded));
        assert_eq!(code_of(&stopped, &gate), GatewayCode::StoppedByUser);
        assert!(
            error_reply(&stopped, &gate)
                .headers()
                .get(RETRY_AFTER)
                .is_none()
        );
    }

    /// A full slot ledger is a capacity, and answers the capacity hint — 503,
    /// `slots_full`, one second, the same hint the connection and body caps give.
    #[test]
    fn the_full_ledger_answers_the_capacity_hint() {
        let gate = Hibernation::new(crate::hibernation_policy::HibernationPolicy::default());
        let full = GatewayError::SlotsFull { slots: 2 };
        assert_eq!(code_of(&full, &gate), GatewayCode::SlotsFull);
        let answer = error_reply(&full, &gate);
        assert_eq!(answer.status(), 503);
        assert_eq!(answer.headers()[RETRY_AFTER], "1");
    }

    /// The dwell and the backoff answer their own codes and their own seconds.
    #[test]
    fn the_dwell_and_the_backoff_answer_their_own_codes_and_their_own_seconds() {
        let gate = Hibernation::new(crate::hibernation_policy::HibernationPolicy::default());
        for (error, code, secs) in [
            (
                GatewayError::SwitchDwell {
                    model: "beta".into(),
                    secs: 12,
                },
                GatewayCode::SwitchDwell,
                "12",
            ),
            (
                GatewayError::SwitchBackoff {
                    model: "beta".into(),
                    secs: 7,
                },
                GatewayCode::SwitchBackoff,
                "7",
            ),
        ] {
            assert_eq!(code_of(&error, &gate), code, "{error}");
            let answer = error_reply(&error, &gate);
            assert_eq!(answer.status(), 503, "{error}");
            assert_eq!(answer.headers()[RETRY_AFTER], secs, "{error}");
        }
    }

    /// The switch's failures answer generic words — the model and no path — and the
    /// host's cause reaches only the log, through `detail()`. BC-18: the fallback names the
    /// model and the fallback, and no time to wait.
    #[test]
    fn the_switch_failures_answer_generic_words_and_keep_the_cause_in_the_log() {
        let gate = Hibernation::new(crate::hibernation_policy::HibernationPolicy::default());
        let failed = GatewayError::SwitchFailed {
            model: "beta".into(),
            cause: "backend executable missing or not executable: /synthetic/dir/program".into(),
        };
        assert_eq!(code_of(&failed, &gate), GatewayCode::ModelUnavailable);
        assert_eq!(failed.status(), 503);
        assert_eq!(
            failed.to_string(),
            "this port could not start beta; the daemon's log says why"
        );
        assert!(
            !failed.to_string().contains('/'),
            "the client reads no path"
        );
        assert_eq!(
            failed.detail().as_deref(),
            Some("backend executable missing or not executable: /synthetic/dir/program"),
            "the log reads the cause"
        );
        assert!(
            error_reply(&failed, &gate)
                .headers()
                .get(RETRY_AFTER)
                .is_none()
        );

        let rejected = GatewayError::SwitchRejected {
            model: "beta".into(),
            cause: "model beta is not in the catalog: /synthetic/dir/catalog".into(),
        };
        assert_eq!(code_of(&rejected, &gate), GatewayCode::Conflict);
        assert_eq!(rejected.status(), 409);
        assert_eq!(
            rejected.to_string(),
            "this port cannot start beta; the catalog row is not startable, the daemon's log says why"
        );
        assert!(!rejected.to_string().contains('/'));
        assert!(rejected.detail().is_some());

        let fell_back = GatewayError::SwitchFellBack {
            model: "beta".into(),
            cause: "spawn /synthetic/dir/program failed".into(),
            serving: "alpha".into(),
        };
        assert_eq!(code_of(&fell_back, &gate), GatewayCode::ModelUnavailable);
        assert_eq!(
            fell_back.to_string(),
            "beta did not start; this port answers for the fallback alpha"
        );
        assert!(
            !fell_back.to_string().contains('/'),
            "the words carry no path"
        );
        assert_eq!(
            fell_back.detail().as_deref(),
            Some(
                "beta did not start: spawn /synthetic/dir/program failed; the fallback alpha is running"
            ),
            "the log carries the cause"
        );
        assert!(
            error_reply(&fell_back, &gate)
                .headers()
                .get(RETRY_AFTER)
                .is_none(),
            "a fallback names no time to wait"
        );

        // The shared refusal of the one attempt: the struct's status, word and sentence.
        let shared = GatewayError::SwitchRefused(std::sync::Arc::new(
            crate::protocol::routing::SwitchRefusal {
                status: 503,
                code: GatewayCode::ModelUnavailable,
                message: "this port could not start beta; the daemon's log says why".into(),
                retry_after: None,
            },
        ));
        assert_eq!(code_of(&shared, &gate), GatewayCode::ModelUnavailable);
        assert_eq!(shared.status(), 503);
        assert_eq!(
            shared.to_string(),
            "this port could not start beta; the daemon's log says why"
        );
        assert!(shared.detail().is_none(), "the shared answer has no detail");
    }
}
