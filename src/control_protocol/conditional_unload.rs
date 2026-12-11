//! Model/process CAS and admission fencing for an explicitly owned manual unload.

use crate::control_error::ControlError;
use crate::hibernation::{ManualUnloadRejection, ManualUnloadReservation};
use crate::protocol::status::TransitionPhase;
use crate::supervisor::{Supervisor, UnloadOutcome};
use crate::sync::LockExt;
use crate::units::{Generation, Pid};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    expected_model: String,
    expected_pid: Option<Pid>,
    expected_pid_start_time: Option<u64>,
    expected_generation: Option<Generation>,
}

/// Why the unload request is not a request this route accepts.
#[derive(Debug, thiserror::Error)]
enum Invalid {
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("expected_pid is required (integer or null)")]
    PidRequired,
    #[error("expected_model must be a nonempty model key")]
    ModelKey,
    #[error("a running expected_pid requires its positive expected_pid_start_time")]
    PidNeedsStartTime,
    #[error("an absent expected_pid cannot have process identity fields")]
    AbsentPidWithIdentity,
    #[error("expected_generation must be positive when supplied")]
    GenerationZero,
}

/// Why the lifecycle refuses an unload that was valid, and the code a client branches on.
#[derive(Debug, thiserror::Error)]
enum Refusal {
    #[error("current primary model/process identity differs from the expected owner")]
    RunningIdentityMismatch,
    #[error("remembered model/process identity differs from the expected owner")]
    RememberedIdentityMismatch,
    #[error("a live approval sidecar is outside the primary admission fence")]
    ApprovalActive,
    #[error("a GPU-lease model resume is pending")]
    ResumePending,
    #[error("primary lifecycle transition is active")]
    TransitionBusy,
    #[error("inference requests remain admitted or running")]
    InferenceBusy,
    #[error("backend activity cannot be confirmed idle")]
    ActivityUnknown,
    #[error("inference admission is in a lifecycle transition")]
    AdmissionTransition,
}

impl Refusal {
    fn code(&self) -> &'static str {
        match self {
            Self::RunningIdentityMismatch | Self::RememberedIdentityMismatch => "identity_mismatch",
            Self::ApprovalActive => "approval_active",
            Self::ResumePending => "resume_pending",
            Self::TransitionBusy | Self::AdmissionTransition => "transition_busy",
            Self::InferenceBusy => "inference_busy",
            Self::ActivityUnknown => "activity_unknown",
        }
    }
}

#[derive(Debug)]
pub(super) struct Error {
    pub control: ControlError,
    pub code: &'static str,
}

impl Error {
    fn conflict(refusal: Refusal) -> Self {
        Self {
            code: refusal.code(),
            control: ControlError::lifecycle_conflict(refusal),
        }
    }

    fn validation(invalid: impl Into<Invalid>) -> Self {
        Self {
            control: ControlError::request_validation(invalid.into()),
            code: "invalid_request",
        }
    }
}

fn parse(body: &str) -> Result<Request, Error> {
    let value: serde_json::Value = serde_json::from_str(body).map_err(Error::validation)?;
    if value.get("expected_pid").is_none() {
        return Err(Error::validation(Invalid::PidRequired));
    }
    let request: Request = serde_json::from_value(value).map_err(Error::validation)?;
    if request.expected_model.trim().is_empty() || request.expected_model.len() > 512 {
        return Err(Error::validation(Invalid::ModelKey));
    }
    match request.expected_pid {
        Some(pid)
            if pid.get() == 0 || request.expected_pid_start_time.is_none_or(|time| time == 0) =>
        {
            return Err(Error::validation(Invalid::PidNeedsStartTime));
        }
        None if request.expected_pid_start_time.is_some()
            || request.expected_generation.is_some() =>
        {
            return Err(Error::validation(Invalid::AbsentPidWithIdentity));
        }
        _ => {}
    }
    if request
        .expected_generation
        .is_some_and(|generation| generation.get() == 0)
    {
        return Err(Error::validation(Invalid::GenerationZero));
    }
    Ok(request)
}

#[derive(Clone, Default)]
struct State {
    model: Option<String>,
    pid: Option<Pid>,
    approval_pid: Option<Pid>,
    pid_start_time: Option<u64>,
    generation: Option<Generation>,
    remembered_model: Option<String>,
    phase: TransitionPhase,
    resume_pending: bool,
    admitted_requests: u64,
}

trait Target {
    type Reservation;
    fn available(&self) -> Result<(), ControlError>;
    fn state(&self) -> State;
    fn reserve_admission(&self) -> Result<Self::Reservation, ManualUnloadRejection>;
    fn restore_admission(&self, reservation: Self::Reservation);
    fn unload(&mut self) -> Result<UnloadOutcome, ControlError>;
}

impl Target for Supervisor {
    type Reservation = ManualUnloadReservation;
    fn available(&self) -> Result<(), ControlError> {
        self.ensure_primary_lifecycle_available()
            .map_err(ControlError::from)
    }

    fn state(&self) -> State {
        let status = self.status_dto();
        State {
            model: self.current_model_key(),
            pid: self.current_pids().0,
            approval_pid: self.current_pids().1,
            pid_start_time: self
                .current_pids()
                .0
                .and_then(crate::platform::process::birth),
            generation: self.performance.process_generation(),
            remembered_model: status.hibernation.remembered_model,
            phase: self.transition_handle().lock_recover().phase,
            resume_pending: status.lease.resume.is_some(),
            admitted_requests: status.hibernation.admitted_requests,
        }
    }

    fn reserve_admission(&self) -> Result<Self::Reservation, ManualUnloadRejection> {
        self.reserve_manual_unload_admission()
    }

    fn restore_admission(&self, reservation: Self::Reservation) {
        reservation.restore();
    }

    fn unload(&mut self) -> Result<UnloadOutcome, ControlError> {
        self.unload_if_current_outcome()
    }
}

fn run(target: &mut impl Target, request: &Request) -> Result<UnloadOutcome, Error> {
    target.available().map_err(|control| Error {
        control,
        code: "lifecycle_conflict",
    })?;
    let state = target.state();
    check_owner(&state, request)?;
    check_quiescent(&state)?;
    if state.is_absent() {
        // Nothing to stop: do not cancel another future target/resume or mutate
        // the admission epoch merely because an old unload request was retried.
        return Ok(UnloadOutcome {
            unloaded_model: None,
            freed_mib: None,
        });
    }
    let reservation = target.reserve_admission().map_err(|reason| match reason {
        ManualUnloadRejection::InferenceBusy => Error::conflict(Refusal::InferenceBusy),
        ManualUnloadRejection::ActivityUnknown => Error::conflict(Refusal::ActivityUnknown),
        ManualUnloadRejection::LifecycleBusy => Error::conflict(Refusal::AdmissionTransition),
    })?;
    unload_fenced(target, &state, reservation)
}

impl State {
    /// Nothing is loaded and nothing is remembered.
    fn is_absent(&self) -> bool {
        self.model.is_none() && self.pid.is_none() && self.remembered_model.is_none()
    }

    /// Whether `after` is still the process this state described, with no approval sidecar.
    fn is_same_live_process_as(&self, after: &Self) -> bool {
        self.pid.is_some()
            && self.pid_start_time.is_some()
            && self.model == after.model
            && self.pid == after.pid
            && self.pid_start_time == after.pid_start_time
            && self.generation == after.generation
            && after.approval_pid.is_none()
    }
}

/// The request names the model and process that are loaded, or, when none is, the remembered
/// model.
fn check_owner(state: &State, request: &Request) -> Result<(), Error> {
    if let Some(model) = &state.model {
        if model != &request.expected_model
            || state.pid != request.expected_pid
            || state.pid.is_none()
            || state.pid_start_time != request.expected_pid_start_time
            || state.pid_start_time.is_none()
            || request
                .expected_generation
                .is_some_and(|generation| state.generation != Some(generation))
        {
            return Err(Error::conflict(Refusal::RunningIdentityMismatch));
        }
    } else if !state.is_absent()
        && (state.pid.is_some()
            || request.expected_pid.is_some()
            || state.remembered_model.as_deref() != Some(request.expected_model.as_str()))
    {
        return Err(Error::conflict(Refusal::RememberedIdentityMismatch));
    }
    Ok(())
}

/// No approval sidecar, pending resume, transition or admitted request stands in the way.
fn check_quiescent(state: &State) -> Result<(), Error> {
    if state.approval_pid.is_some() {
        return Err(Error::conflict(Refusal::ApprovalActive));
    }
    if state.resume_pending {
        return Err(Error::conflict(Refusal::ResumePending));
    }
    if state.phase.is_moving() {
        return Err(Error::conflict(Refusal::TransitionBusy));
    }
    if state.admitted_requests != 0 {
        return Err(Error::conflict(Refusal::InferenceBusy));
    }
    Ok(())
}

/// Unloads with admission fenced by `reservation`. A failure before the process was terminated
/// reopens admission.
fn unload_fenced<T: Target>(
    target: &mut T,
    before: &State,
    reservation: T::Reservation,
) -> Result<UnloadOutcome, Error> {
    match target.unload() {
        Ok(outcome) => Ok(outcome),
        Err(control) => {
            let after = target.state();
            // An error before process termination must not leave a live backend
            // permanently fenced. Never reopen a changed/stopped process or
            // supersede a newer lifecycle authority.
            if before.is_same_live_process_as(&after) && target.available().is_ok() {
                target.restore_admission(reservation);
            }
            Err(Error {
                control,
                code: "unload_failed",
            })
        }
    }
}

/// Caller must retain the supervisor mutex for validation, fencing and unload.
pub(super) fn unload_if_current(
    supervisor: &mut Supervisor,
    body: &str,
) -> Result<UnloadOutcome, Error> {
    run(supervisor, &parse(body)?)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::control_error::Cause;
    use crate::units::Mib;
    use std::cell::Cell;

    struct Fake {
        state: State,
        unavailable: bool,
        admission: Option<ManualUnloadRejection>,
        reserved: Cell<bool>,
        unloads: usize,
        unload_error: bool,
        stop_before_error: bool,
    }

    impl Fake {
        /// The error of an unload that fails, after the process stopped if `stop_before_error`.
        fn failed_unload(&mut self) -> ControlError {
            if self.stop_before_error {
                self.state.pid = None;
            }
            ControlError::Launch(Cause::message("cache restore or stop failed"))
        }
    }

    impl Target for Fake {
        type Reservation = ();
        fn available(&self) -> Result<(), ControlError> {
            if self.unavailable {
                Err(ControlError::LifecycleConflict(Cause::message(
                    "lease or probe owns lifecycle",
                )))
            } else {
                Ok(())
            }
        }
        fn state(&self) -> State {
            self.state.clone()
        }
        fn reserve_admission(&self) -> Result<(), ManualUnloadRejection> {
            if let Some(reason) = self.admission {
                Err(reason)
            } else {
                self.reserved.set(true);
                Ok(())
            }
        }
        fn restore_admission(&self, _reservation: Self::Reservation) {
            self.reserved.set(false);
        }
        fn unload(&mut self) -> Result<UnloadOutcome, ControlError> {
            assert!(
                self.reserved.get(),
                "admission must be fenced before teardown"
            );
            self.unloads += 1;
            if self.unload_error {
                return Err(self.failed_unload());
            }
            let model = self.state.model.take();
            self.state = State::default();
            Ok(UnloadOutcome {
                unloaded_model: model,
                freed_mib: Some(Mib::from(123)),
            })
        }
    }

    fn fake() -> Fake {
        Fake {
            state: State {
                model: Some("jarvis".into()),
                pid: Some(Pid::from(42)),
                pid_start_time: Some(100),
                generation: Some(Generation::from(7)),
                phase: TransitionPhase::Ready,
                ..State::default()
            },
            unavailable: false,
            admission: None,
            reserved: Cell::new(false),
            unloads: 0,
            unload_error: false,
            stop_before_error: false,
        }
    }

    fn request() -> Request {
        parse(r#"{"expected_model":"jarvis","expected_pid":42,"expected_pid_start_time":100,"expected_generation":7}"#).unwrap()
    }

    #[test]
    fn error_text_and_codes_are_unchanged() {
        let json = serde_json::from_str::<serde_json::Value>("{").unwrap_err();
        let json_text = json.to_string();
        let invalid = [
            (Invalid::Json(json), json_text),
            (
                Invalid::PidRequired,
                "expected_pid is required (integer or null)".to_owned(),
            ),
            (
                Invalid::ModelKey,
                "expected_model must be a nonempty model key".into(),
            ),
            (
                Invalid::PidNeedsStartTime,
                "a running expected_pid requires its positive expected_pid_start_time".into(),
            ),
            (
                Invalid::AbsentPidWithIdentity,
                "an absent expected_pid cannot have process identity fields".into(),
            ),
            (
                Invalid::GenerationZero,
                "expected_generation must be positive when supplied".into(),
            ),
        ];
        for (reason, text) in invalid {
            let error = Error::validation(reason);
            assert_eq!(
                (
                    error.control.status(),
                    error.code,
                    error.control.to_string()
                ),
                (400, "invalid_request", text)
            );
        }
        let refusals = [
            (
                Refusal::RunningIdentityMismatch,
                "identity_mismatch",
                "current primary model/process identity differs from the expected owner",
            ),
            (
                Refusal::RememberedIdentityMismatch,
                "identity_mismatch",
                "remembered model/process identity differs from the expected owner",
            ),
            (
                Refusal::ApprovalActive,
                "approval_active",
                "a live approval sidecar is outside the primary admission fence",
            ),
            (
                Refusal::ResumePending,
                "resume_pending",
                "a GPU-lease model resume is pending",
            ),
            (
                Refusal::TransitionBusy,
                "transition_busy",
                "primary lifecycle transition is active",
            ),
            (
                Refusal::InferenceBusy,
                "inference_busy",
                "inference requests remain admitted or running",
            ),
            (
                Refusal::ActivityUnknown,
                "activity_unknown",
                "backend activity cannot be confirmed idle",
            ),
            (
                Refusal::AdmissionTransition,
                "transition_busy",
                "inference admission is in a lifecycle transition",
            ),
        ];
        for (refusal, code, text) in refusals {
            let error = Error::conflict(refusal);
            assert_eq!(
                (
                    error.control.status(),
                    error.code,
                    error.control.to_string()
                ),
                (409, code, text.to_owned())
            );
        }
    }

    #[test]
    fn malformed_identity_is_rejected_before_any_action() {
        for body in [
            "{}",
            "[]",
            "not-json",
            r#"{"expected_model":"","expected_pid":null}"#,
            r#"{"expected_model":"jarvis","expected_pid":42}"#,
            r#"{"expected_model":"jarvis","expected_pid":0,"expected_pid_start_time":100}"#,
            r#"{"expected_model":"jarvis","expected_pid":null,"expected_generation":7}"#,
            r#"{"expected_model":"jarvis","expected_pid":42,"expected_pid_start_time":100,"extra":true}"#,
        ] {
            assert_eq!(parse(body).unwrap_err().code, "invalid_request");
        }
    }

    #[test]
    fn model_pid_start_tick_and_generation_mismatches_never_unload() {
        for field in 0..4 {
            let mut target = fake();
            match field {
                0 => target.state.model = Some("foreign".into()),
                1 => target.state.pid = Some(Pid::from(43)),
                2 => target.state.pid_start_time = Some(101),
                _ => target.state.generation = Some(Generation::from(8)),
            }
            assert_eq!(
                run(&mut target, &request()).unwrap_err().code,
                "identity_mismatch"
            );
            assert_eq!(target.unloads, 0);
            assert!(!target.reserved.get());
        }
    }

    #[test]
    fn leases_reservations_transitions_and_pending_resumes_are_conflicts() {
        for field in 0..3 {
            let mut target = fake();
            match field {
                0 => target.unavailable = true,
                1 => target.state.phase = TransitionPhase::Loading,
                _ => target.state.resume_pending = true,
            }
            assert!(run(&mut target, &request()).is_err());
            assert_eq!(target.unloads, 0);
            assert!(!target.reserved.get());
        }
    }

    #[test]
    fn admitted_requests_or_a_racing_admission_keep_the_model_loaded() {
        let mut target = fake();
        target.state.admitted_requests = 1;
        assert_eq!(
            run(&mut target, &request()).unwrap_err().code,
            "inference_busy"
        );
        assert_eq!(target.unloads, 0);
        target.state.admitted_requests = 0;
        target.admission = Some(ManualUnloadRejection::InferenceBusy);
        assert_eq!(
            run(&mut target, &request()).unwrap_err().code,
            "inference_busy"
        );
        assert_eq!(target.unloads, 0);
    }

    #[test]
    fn uncertain_activity_and_lifecycle_admission_are_not_retryable_busy() {
        for (reason, code) in [
            (ManualUnloadRejection::ActivityUnknown, "activity_unknown"),
            (ManualUnloadRejection::LifecycleBusy, "transition_busy"),
        ] {
            let mut target = fake();
            target.admission = Some(reason);
            assert_eq!(run(&mut target, &request()).unwrap_err().code, code);
            assert_eq!(target.unloads, 0);
        }
    }

    #[test]
    fn live_approval_is_never_stopped_even_without_a_primary() {
        for primary in [false, true] {
            let mut target = fake();
            if !primary {
                target.state = State::default();
            }
            target.state.approval_pid = Some(Pid::from(99));
            assert_eq!(
                run(&mut target, &request()).unwrap_err().code,
                "approval_active"
            );
            assert_eq!(target.unloads, 0);
            assert!(!target.reserved.get());
        }
    }

    #[test]
    fn unload_error_reopens_only_the_same_still_live_primary() {
        for stopped in [false, true] {
            let mut target = fake();
            target.unload_error = true;
            target.stop_before_error = stopped;
            assert_eq!(
                run(&mut target, &request()).unwrap_err().code,
                "unload_failed"
            );
            assert_eq!(target.reserved.get(), stopped);
            assert_eq!(target.unloads, 1);
        }
    }

    #[test]
    fn owned_unload_is_fenced_no_fallback_and_idempotent() {
        let mut target = fake();
        assert_eq!(
            run(&mut target, &request())
                .unwrap()
                .unloaded_model
                .as_deref(),
            Some("jarvis")
        );
        assert_eq!(target.unloads, 1);
        assert!(
            run(&mut target, &request())
                .unwrap()
                .unloaded_model
                .is_none()
        );
        assert_eq!(target.unloads, 1);
    }

    #[test]
    fn sleeping_identity_can_be_stopped_but_foreign_remembered_target_is_preserved() {
        let mut target = fake();
        target.state.model = None;
        target.state.pid = None;
        target.state.remembered_model = Some("jarvis".into());
        let request = parse(r#"{"expected_model":"jarvis","expected_pid":null}"#).unwrap();
        assert!(run(&mut target, &request).is_ok());
        assert_eq!(target.unloads, 1);
        target.state.remembered_model = Some("foreign".into());
        assert_eq!(
            run(&mut target, &request).unwrap_err().code,
            "identity_mismatch"
        );
        assert_eq!(target.state.remembered_model.as_deref(), Some("foreign"));
    }
}
