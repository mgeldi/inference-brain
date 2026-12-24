//! The routes of the control API: `dispatch` turns one parsed request (method, path, body) into a
//! status code and a JSON body. HTTP routing translates typed lifecycle errors at a single boundary
//! (`ControlError::reply`).
//!
//! Reads are answered from the control plane's published snapshots, so a read never waits for the
//! lifecycle lock; `/requests` is the daemon's request history. `/shutdown`,
//! `/context-probe/cancel`, `POST /energy/tariff` and `POST /gateway/token` are answered without
//! the lifecycle worker. Every other mutation is
//! submitted to the one lifecycle worker (`ControlPlane::submit`), which reloads the catalog, runs
//! the route's function (`mutation`) and republishes the snapshots.

use crate::control_error::ControlError;
use crate::control_error::error_json;
use crate::launch::LaunchRequest;
use crate::protocol::error::PREFLIGHT_BLOCKED;
use crate::protocol::requests::{
    LeaseRelease, LeaseRequest, ModeRequest, ProbeRequest, SwitchRequest,
};
use crate::supervisor::{
    Credentials, EventSubject, Supervisor, SupervisorError, SwitchOutcome, ask_for_switch,
    preflight_facts,
};
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventSeverity};
use crate::units::{Pid, Port};
use context::ConnectionContext;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

pub(crate) mod archived;
#[cfg(all(test, unix))]
mod archived_tests;
mod conditional_restart;
mod conditional_unload;
pub(crate) mod context;
mod gateway_token;
mod member_missing;
mod model_loading;
mod port_in_use;
#[cfg(test)]
mod preflight_block_tests;

use archived::{MODEL_ARCHIVED, is_archived_refusal};
use member_missing::{MEMBER_MISSING, is_member_missing};

type Response = (u16, String);

/// A 200 reply: the body of `outcome` with `"ok": true` added.
fn ok_reply(outcome: &impl serde::Serialize) -> Response {
    let mut value = crate::protocol::to_value(outcome);
    value["ok"] = true.into();
    (200, value.to_string())
}

/// Routes that act on the installed catalog. A valid edit that cannot be
/// installed must not let them run against the stale one, as `main` refused
/// before the control plane; other routes read what is installed and proceed.
fn needs_installed_config(path: &str) -> bool {
    matches!(
        path,
        "/switch"
            | "/stop"
            | "/fallback"
            | "/restart"
            | "/restart-if-current"
            | "/mode"
            | "/unload"
            | "/unload-if-current"
            | "/start"
    )
}

/// The installed catalog is stale because a valid edit could not be put in place.
#[derive(Debug, thiserror::Error)]
#[error("config reload failed: {0}")]
struct ReloadFailed(#[source] SupervisorError);

fn reload_error(error: SupervisorError) -> ControlError {
    match error {
        SupervisorError::ShuttingDown => ControlError::ShuttingDown,
        other => ControlError::lifecycle_conflict(ReloadFailed(other)),
    }
}

/// The reply of a lifecycle route. A switch the memory preflight refuses is named by its code
/// (`PREFLIGHT_BLOCKED`) and carries the figures of that check as `preflight_facts`, beside the
/// unchanged status and words; a switch that named an archived row is named by `model_archived`,
/// one whose model lacks a file its engine needs by `member_missing`; every other refusal is plain.
pub(crate) fn outcome(result: Result<SwitchOutcome, ControlError>) -> Response {
    match result {
        Ok(outcome) => ok_reply(&outcome),
        Err(ref error) if let Some(facts) = preflight_facts(error) => {
            error.coded_reply_with_facts(PREFLIGHT_BLOCKED, facts)
        }
        // The status and the words stay what the refusal always was; the code is what a client
        // branches on, so the tray, the window and the CLI leave the row out without reading a
        // sentence (rule 3).
        Err(ref error) if is_archived_refusal(error) => error.coded_reply(MODEL_ARCHIVED),
        Err(ref error) if model_loading::is_paused(error) => {
            error.coded_reply(model_loading::PAUSED)
        }
        Err(ref error) if is_member_missing(error) => error.coded_reply(MEMBER_MISSING),
        Err(ref error) if let Some(port) = port_in_use::port_in_use(error) => {
            port_in_use::reply(error, port)
        }
        Err(error) => error.reply(),
    }
}

pub(crate) fn dispatch(
    context: &ConnectionContext,
    method: &str,
    path: &str,
    body: &str,
) -> Response {
    if method == "GET" {
        if path == "/requests" {
            return (200, context.request_history.lock_recover().json());
        }
        return context
            .control
            .read(path)
            .unwrap_or_else(|| error_json(404, "not found"));
    }
    if method != "POST" {
        return error_json(404, "not found");
    }
    if path == "/shutdown" {
        return match &context.shutdown_requested {
            Some(shutdown) => {
                context.control.request_shutdown();
                shutdown.store(true, Ordering::SeqCst);
                if let Some(mut supervisor) = context.supervisor.try_lock_recover() {
                    supervisor.request_shutdown();
                }
                ok_true()
            }
            None => error_json(503, "shutdown unavailable"),
        };
    }
    if path == "/energy/tariff" {
        return context.control.set_tariff(body);
    }
    if path == "/gateway/token" {
        return gateway_token::reload(&context.supervisor);
    }
    if path == "/context-probe/cancel" {
        let response = context.context_probe.cancel_json();
        context.control.publish_probe(&context.context_probe);
        return (200, response);
    }
    let owned = context.clone();
    let path = path.to_owned();
    let body = body.to_owned();
    context.control.submit(move || {
        let reloaded = owned.control.reload_config(&owned.supervisor);
        if owned.control.shutting_down() {
            return ControlError::ShuttingDown.reply();
        }
        if let Err(error) = reloaded
            && needs_installed_config(&path)
        {
            return reload_error(error).reply();
        }
        let response = mutation(&owned, &path, &body);
        owned.control.publish(&owned.supervisor);
        owned.control.publish_probe(&owned.context_probe);
        response
    })
}

/// The routes that change the model or the daemon, one function each. The lifecycle worker runs
/// them one at a time, with the catalog reloaded.
fn mutation(context: &ConnectionContext, path: &str, body: &str) -> Response {
    let supervisor = &context.supervisor;
    match path {
        "/hibernation" => set_hibernation(supervisor, body),
        "/model-loading" => model_loading::set(supervisor, body),
        "/switch" => switch(context, body),
        "/stop" => outcome(supervisor.lock_recover().stop_to_fallback_outcome()),
        "/lease" => acquire_lease(supervisor, body),
        "/lease/release" => release_lease(supervisor, body),
        "/lease/revoke" => revoke_leases(supervisor),
        "/unload-if-current" => unload_if_current(supervisor, body),
        "/unload" => unload(supervisor),
        "/start" => start(context),
        "/fallback" => fallback(supervisor),
        "/restart" => restart(supervisor),
        "/restart-if-current" => conditional_restart::restart(supervisor, body),
        "/mode" => set_mode(supervisor, body),
        "/context-probe/estimate" => estimate_context_probe(context, body),
        "/context-probe/start" => start_context_probe(context, body),
        "/context-probe/apply" => apply_context_probe(context),
        _ => error_json(404, "not found"),
    }
}

fn ok_true() -> Response {
    (200, "{\"ok\":true}".into())
}

fn set_hibernation(supervisor: &Mutex<Supervisor>, body: &str) -> Response {
    let policy = match serde_json::from_str::<crate::hibernation_policy::HibernationPolicy>(body) {
        Ok(policy) => policy,
        Err(error) => return ControlError::request_validation(error).reply(),
    };
    let result = supervisor.lock_recover().set_hibernation_policy(&policy);
    match result {
        Ok(status) => (200, status.to_string()),
        Err(error) => ControlError::request_validation(error).reply(),
    }
}

/// The credentials of the launch a route is about to start in place of the running model, read
/// before the route takes the Supervisor lock for the switch (and so before the old model
/// stops): a short lock names the launch and takes a snapshot of the catalog, and the keyring is
/// read with no lock held. A launch the snapshot cannot start is not an error here; the locked
/// switch reports it, in its own order. Nor is a lifecycle that is reserved (a context probe, a
/// GPU lease, a daemon that is shutting down): the locked switch answers that first, so the
/// keyring is not read for a request that is refused anyway. A credential that cannot be read is
/// the error: the route replies with it and the model that serves keeps serving.
fn credentials_before_lock(
    supervisor: &Mutex<Supervisor>,
    launch: impl FnOnce(&Supervisor) -> Option<LaunchRequest>,
) -> Result<Credentials, ControlError> {
    let (inputs, request) = {
        let guard = supervisor.lock_recover();
        if guard.model_loading_paused() || guard.ensure_primary_lifecycle_available().is_err() {
            return Ok(Credentials::BeforeStop);
        }
        (guard.launch_inputs(), launch(&guard))
    };
    let Some(request) = request else {
        return Ok(Credentials::BeforeStop);
    };
    match inputs.credentials_for(&request) {
        // A hold that began while the keyring was read still wins: the locked switch says so.
        Err(_)
            if supervisor
                .lock_recover()
                .ensure_primary_lifecycle_available()
                .is_err() =>
        {
            Ok(Credentials::BeforeStop)
        }
        read => read,
    }
}

fn switch(context: &ConnectionContext, body: &str) -> Response {
    let (request, overridden) = match SwitchRequest::parse(body) {
        Ok(request) => {
            let overridden = request.override_preflight;
            (launch_request(request), overridden)
        }
        Err(error) => return ControlError::request_validation(error).reply(),
    };
    let credentials = match credentials_before_lock(&context.supervisor, |_| Some(request.clone()))
    {
        Ok(credentials) => credentials,
        Err(error) => return error.reply(),
    };
    let preflight = ask_for_switch(&context.supervisor, &request, overridden);
    let result = context
        .supervisor
        .lock_recover()
        .switch_selected_model_outcome_checked(
            request,
            credentials,
            preflight,
            EventKind::Switched,
        );
    remember_loaded_model(context, &result);
    outcome(result)
}

fn fallback(supervisor: &Mutex<Supervisor>) -> Response {
    let credentials =
        match credentials_before_lock(supervisor, |s| Some(s.fallback_launch_request())) {
            Ok(credentials) => credentials,
            Err(error) => return error.reply(),
        };
    outcome(
        supervisor
            .lock_recover()
            .select_fallback_outcome_with(credentials),
    )
}

fn restart(supervisor: &Mutex<Supervisor>) -> Response {
    let credentials = match credentials_before_lock(supervisor, Supervisor::restart_request) {
        Ok(credentials) => credentials,
        Err(error) => return error.reply(),
    };
    outcome(supervisor.lock_recover().restart_outcome_with(credentials))
}

fn acquire_lease(supervisor: &Mutex<Supervisor>, body: &str) -> Response {
    let lease = match LeaseRequest::parse(body) {
        Ok(lease) => lease,
        Err(error) => return ControlError::request_validation(error).reply(),
    };
    let result = supervisor.lock_recover().acquire_gpu_lease(
        &lease.holder,
        Pid::from(lease.pid),
        lease.reason,
    );
    match result {
        Ok(grant) => ok_reply(&grant),
        Err(error) => error.reply(),
    }
}

fn release_lease(supervisor: &Mutex<Supervisor>, body: &str) -> Response {
    let LeaseRelease { lease_id } = match LeaseRelease::parse(body) {
        Ok(release) => release,
        Err(error) => return ControlError::request_validation(error).reply(),
    };
    if supervisor.lock_recover().release_gpu_lease(&lease_id) {
        ok_true()
    } else {
        error_json(404, &format!("unknown lease {lease_id}"))
    }
}

fn revoke_leases(supervisor: &Mutex<Supervisor>) -> Response {
    let result = supervisor.lock_recover().revoke_gpu_leases();
    match result {
        Ok(()) => ok_true(),
        Err(error) => error.reply(),
    }
}

fn unload_if_current(supervisor: &Mutex<Supervisor>, body: &str) -> Response {
    let mut supervisor = supervisor.lock_recover();
    match conditional_unload::unload_if_current(&mut supervisor, body) {
        Ok(unloaded) => ok_reply(&unloaded),
        Err(error) => error.control.coded_reply(error.code),
    }
}

fn unload(supervisor: &Mutex<Supervisor>) -> Response {
    let result = supervisor.lock_recover().unload_outcome();
    match result {
        Ok(unloaded) => ok_reply(&unloaded),
        Err(error) => error.reply(),
    }
}

fn start(context: &ConnectionContext) -> Response {
    let config = context.supervisor.lock_recover().config_snapshot();
    let (request, event) =
        crate::last_model::initial_launch_request(&config, context.last_model_file.as_deref());
    let result = context
        .supervisor
        .lock_recover()
        .start_outcome(request, event);
    remember_loaded_model(context, &result);
    outcome(result)
}

fn set_mode(supervisor: &Mutex<Supervisor>, body: &str) -> Response {
    let request = match ModeRequest::parse(body) {
        Ok(request) => request,
        Err(error) => return ControlError::request_validation(error).reply(),
    };
    let mode = match crate::runtime_modes::mode_launch_for_request(&request) {
        Ok(mode) => mode,
        Err(error) => return ControlError::request_validation(error).reply(),
    };
    // A mode the running model cannot take is not an error here: the locked change says why.
    let credentials = match credentials_before_lock(supervisor, |s| {
        s.mode_request(mode.clone())
            .ok()
            .map(|(request, _)| request)
    }) {
        Ok(credentials) => credentials,
        Err(error) => return error.reply(),
    };
    let result = supervisor.lock_recover().set_mode_with(mode, credentials);
    match result {
        Ok(()) => ok_true(),
        Err(error) => ControlError::from(error).reply(),
    }
}

/// An estimate that cannot be made is a `400`, whatever the reason, as the route answers.
fn estimate_context_probe(context: &ConnectionContext, body: &str) -> Response {
    let request = match ProbeRequest::parse(body) {
        Ok(request) => request,
        Err(error) => return ControlError::request_validation(error).reply(),
    };
    crate::context_probe::estimate_response(
        &context.supervisor,
        &context.gpu,
        &context.context_probe,
        &request,
    )
}

/// A probe that cannot start is a `409`, a body that cannot be read included.
fn start_context_probe(context: &ConnectionContext, body: &str) -> Response {
    let request = match ProbeRequest::parse(body) {
        Ok(request) => request,
        Err(error) => return ControlError::lifecycle_conflict(error).reply(),
    };
    match context
        .context_probe
        .start_json(&request, &context.supervisor, Arc::clone(&context.gpu))
    {
        Ok(body) => (200, body),
        Err(error) => ControlError::lifecycle_conflict(error).reply(),
    }
}

fn apply_context_probe(context: &ConnectionContext) -> Response {
    let Some(path) = &context.config_path else {
        return error_json(503, "config path unavailable");
    };
    match context
        .context_probe
        .apply_last_recommendation_json(path, &context.supervisor)
    {
        Ok(body) => (200, body),
        Err(error) => ControlError::lifecycle_conflict(error).reply(),
    }
}

/// Writes the model that is now loaded where the next daemon start looks for it. The switch has
/// happened by now, so a file that cannot be written is a daemon event, not a failed request.
fn remember_loaded_model(
    context: &ConnectionContext,
    result: &Result<SwitchOutcome, ControlError>,
) {
    let (Ok(outcome), Some(path)) = (result, &context.last_model_file) else {
        return;
    };
    if outcome.fallback_cause.is_some() {
        return;
    }
    if let Err(error) = crate::last_model::remember_last_model(path, &outcome.active_model) {
        context.supervisor.lock_recover().record_event(
            EventKind::LastModelWriteFailed,
            EventSeverity::Warn,
            error.to_string(),
            EventSubject::model(Some(outcome.active_model.clone())),
        );
    }
}

/// The launch a switch asks for: the catalog's own arguments, no extras.
fn launch_request(request: SwitchRequest) -> LaunchRequest {
    LaunchRequest {
        model: request.model,
        preset: request.preset,
        port: request.port.map(Port::from),
        extra_args: Vec::new(),
    }
}

#[cfg(all(test, unix))]
mod credential_routes_tests;

#[cfg(all(test, unix))]
mod last_model_tests;

#[cfg(all(test, unix))]
mod request_body_tests;

#[cfg(all(test, unix))]
mod switch_preflight_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::context_probe::ContextProbeManager;
    use crate::control_error::Cause;
    use crate::control_plane::ControlPlane;
    use crate::gpu::GpuCollector;
    use crate::supervisor::Supervisor;
    use crate::telemetry::RequestHistory;
    use crate::testkit::backend::{isolate_cache_dirs, write_fake_server};
    use crate::testkit::{PATIENCE, TempDir, wait_until};
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");

    #[test]
    fn a_coded_error_is_the_typed_error_plus_its_code() {
        let gpu_lent = || ControlError::LifecycleConflict(Cause::message("GPU is lent"));
        let (status, body) = gpu_lent().coded_reply("lifecycle_conflict");

        assert_eq!(status, 409);
        assert_eq!(
            body,
            r#"{"ok":false,"error":"GPU is lent","error_code":"lifecycle_conflict"}"#
        );
        let (plain_status, plain) = gpu_lent().reply();
        assert_eq!(
            (plain_status, plain.as_str()),
            (409, r#"{"ok":false,"error":"GPU is lent"}"#)
        );
    }

    /// The control API's error replies are wire behaviour that dsh, the tray, the terminal UI and
    /// the desktop app read: the status code and the exact bytes of the body, for every category.
    /// The expected status and bytes were captured from the code before
    /// `ControlError::status()` replaced the status match; only how a case is built has changed.
    #[test]
    fn control_error_json_shape_is_unchanged() {
        type Build = fn() -> ControlError;
        let cases: [(Build, u16, &str); 6] = [
            (
                || ControlError::RequestValidation(Cause::message("unknown model: nope")),
                400,
                r#"{"ok":false,"error":"unknown model: nope"}"#,
            ),
            (
                || ControlError::from(SupervisorError::PrimaryLifecycleReserved),
                409,
                r#"{"ok":false,"error":"primary lifecycle is reserved by an active context probe"}"#,
            ),
            (
                || ControlError::ShuttingDown,
                503,
                r#"{"ok":false,"error":"daemon is shutting down"}"#,
            ),
            (
                || {
                    ControlError::launch(SupervisorError::Spawn {
                        program: "/bin/serve".into(),
                        source: std::io::Error::from_raw_os_error(2),
                    })
                },
                502,
                r#"{"ok":false,"error":"spawn /bin/serve: No such file or directory (os error 2)"}"#,
            ),
            (
                || ControlError::from(std::io::Error::other("disk full")),
                500,
                r#"{"ok":false,"error":"disk full"}"#,
            ),
            (
                || ControlError::RequestValidation(Cause::message("say \"no\"\nthen \\ stop")),
                400,
                r#"{"ok":false,"error":"say \"no\"\nthen \\ stop"}"#,
            ),
        ];
        for (build, status, body) in cases {
            let message = build().to_string();
            assert_eq!(build().reply(), (status, body.to_string()), "{message}");
            let coded = format!(r#"{},"error_code":"some_code"}}"#, &body[..body.len() - 1]);
            assert_eq!(
                build().coded_reply("some_code"),
                (status, coded),
                "{message}"
            );
        }
    }

    #[test]
    fn an_ok_reply_adds_ok_after_the_fields_of_the_outcome() {
        let (status, body) = ok_reply(&serde_json::json!({"unloaded": true}));

        assert_eq!(
            (status, body.as_str()),
            (200, r#"{"unloaded":true,"ok":true}"#)
        );
    }
    const LEASE_ERROR: &str = crate::supervisor::PRIMARY_LIFECYCLE_RESERVED_ERROR;

    fn test_context(
        supervisor: Arc<Mutex<Supervisor>>,
        config_path: Option<PathBuf>,
    ) -> ConnectionContext {
        let gpu = Arc::new(GpuCollector::new());
        let context_probe = Arc::new(ContextProbeManager::new(PathBuf::from(
            "unused-probe-output",
        )));
        let control = ControlPlane::start(
            Arc::clone(&supervisor),
            Arc::clone(&gpu),
            Arc::clone(&context_probe),
            config_path.clone(),
            Arc::new(AtomicBool::new(false)),
        );
        ConnectionContext {
            control,
            supervisor,
            request_history: Arc::new(Mutex::new(RequestHistory::new(8))),
            gpu,
            context_probe,
            config_path,
            last_model_file: None,
            shutdown_requested: None,
            terminal_output: false,
        }
    }

    /// The context-probe routes answer with the category of the route, not of the message: an
    /// estimate that cannot be made is a `400`, a probe that cannot start or a result that cannot
    /// be applied is a `409`.
    #[test]
    fn context_probe_failures_answer_with_the_category_of_their_route() {
        let temp = TempDir::new("probe-route-errors");
        let config_path = temp.join("catalog.toml");
        std::fs::write(&config_path, CATALOG).unwrap();
        let supervisor = Arc::new(Mutex::new(Supervisor::new(
            crate::config::parse_config(CATALOG).unwrap(),
            None,
        )));
        let context = test_context(supervisor, Some(config_path));

        let estimate = mutation(&context, "/context-probe/estimate", r#"{"model":"nope"}"#);
        let start = mutation(&context, "/context-probe/start", r#"{"model":"nope"}"#);
        let apply = mutation(&context, "/context-probe/apply", "{}");

        let unknown = r#"{"ok":false,"error":"unknown model: nope"}"#;
        assert_eq!(estimate, (400, unknown.to_owned()));
        assert_eq!(start, (409, unknown.to_owned()));
        assert_eq!(
            apply,
            (
                409,
                r#"{"ok":false,"error":"no completed context probe result to apply"}"#.to_owned()
            )
        );
    }

    #[test]
    fn conditional_unload_route_is_strict_and_idempotent_when_stopped() {
        let supervisor = Arc::new(Mutex::new(Supervisor::new(
            crate::config::parse_config(CATALOG).unwrap(),
            None,
        )));
        let context = test_context(supervisor, None);
        let (status, body) = mutation(&context, "/unload-if-current", "{}");
        assert_eq!(status, 400, "{body}");
        let (status, body) = mutation(
            &context,
            "/unload-if-current",
            "{\"expected_model\":\"llama-test\",\"expected_pid\":null}",
        );
        assert_eq!(status, 200, "{body}");
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["ok"], true);
        assert!(body["unloaded_model"].is_null());
        assert!(body["freed_mib"].is_null());
    }

    #[test]
    fn conditional_unload_keeps_real_probe_and_gpu_lease_guards() {
        let supervisor = Arc::new(Mutex::new(Supervisor::new(
            crate::config::parse_config(CATALOG).unwrap(),
            None,
        )));
        let context = test_context(Arc::clone(&supervisor), None);
        let probe = supervisor
            .lock_recover()
            .acquire_context_probe_lease()
            .unwrap();
        let body = "{\"expected_model\":\"llama-test\",\"expected_pid\":null}";
        let (status, error) = mutation(&context, "/unload-if-current", body);
        assert_eq!(status, 409, "{error}");
        assert!(error.contains("lifecycle_conflict"));
        supervisor
            .lock_recover()
            .lease
            .release_context_probe_lease(&probe)
            .unwrap();
        let lease = supervisor
            .lock_recover()
            .acquire_gpu_lease("foreign-fixture", Pid::from(std::process::id()), None)
            .unwrap();
        let (status, error) = mutation(&context, "/unload-if-current", body);
        assert_eq!(status, 409, "{error}");
        assert!(error.contains("GPU is lent to"));
        assert!(supervisor.lock_recover().release_gpu_lease(&lease.lease_id));
    }

    #[test]
    fn conditional_unload_stops_only_the_owned_fake_process_without_fallback() {
        let dir = TempDir::new("control-protocol");
        let log = dir.join("launches");
        let program = dir.join("backend");
        write_fake_server(
            &program,
            &format!(
                "#!/bin/sh\necho launch >> {}\nexec sleep 60\n",
                log.display()
            ),
        );
        std::fs::write(dir.join("test.gguf"), b"fixture weights").unwrap();
        let mut config = crate::config::parse_config(CATALOG).unwrap();
        isolate_cache_dirs(&mut config, &dir);
        config.settings.model_dir = dir.path().to_path_buf();
        config.backends.get_mut("llama-cpp").unwrap().program = program;
        // The claimed pair, kept: the port is bound by the gateway this fixture publishes a
        // real launch to, and the backend child carries the derived port in its command line.
        let public_port = crate::test_ports::reserve_gateway_port_claimed(true);
        config.settings.default_port = Port::from(public_port);
        let last_model = dir.join("last-model");
        std::fs::write(&last_model, "llama-test\n").unwrap();
        let supervisor = Arc::new(Mutex::new(Supervisor::new(
            config,
            Some(last_model.clone()),
        )));
        let admission = supervisor.lock_recover().sleep.admission();
        let events = supervisor.lock_recover().event_log();
        let gateway =
            crate::inference_gateway::GatewayPorts::new(&supervisor, events, admission.clone())
                .unwrap();
        supervisor
            .lock_recover()
            .configure_gateway(
                gateway,
                &crate::hibernation_policy::HibernationPolicy::default(),
                dir.join("policy"),
            )
            .unwrap();
        supervisor.lock_recover().start_fallback().unwrap();
        wait_until(
            "the fake child to start before its teardown is tested",
            PATIENCE,
            || log.exists(),
        );
        admission.mark_ready();
        supervisor
            .lock_recover()
            .transition_handle()
            .lock_recover()
            .phase = crate::protocol::status::TransitionPhase::Ready;
        let status =
            crate::protocol::to_value(&supervisor.lock_recover().control_snapshot().status);
        let pid = u32::try_from(status["pid"].as_u64().unwrap()).unwrap();
        assert_eq!(
            status["pid_start_time"].as_u64(),
            crate::platform::process::birth(Pid::from(pid))
        );
        assert!(status["process_generation"].as_u64().is_some_and(|n| n > 0));
        let body = serde_json::json!({"expected_model":"llama-test", "expected_pid":pid,
            "expected_pid_start_time":status["pid_start_time"], "expected_generation":status["process_generation"]}).to_string();
        let context = test_context(Arc::clone(&supervisor), None);
        let permit = admission.admit(Port::from(public_port)).unwrap();
        let (code, error) = mutation(&context, "/unload-if-current", &body);
        assert_eq!(code, 409, "{error}");
        assert!(error.contains("inference_busy"));
        assert_eq!(
            supervisor.lock_recover().current_pids().0,
            Some(Pid::from(pid))
        );
        drop(permit);
        let (code, outcome) = mutation(&context, "/unload-if-current", &body);
        assert_eq!(code, 200, "{outcome}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&outcome).unwrap()["unloaded_model"],
            "llama-test"
        );
        assert_eq!(supervisor.lock_recover().current_pids(), (None, None));
        assert!(crate::platform::process::birth(Pid::from(pid)).is_none());
        assert!(admission.admit(Port::from(public_port)).is_err());
        assert_eq!(
            std::fs::read_to_string(last_model).unwrap().trim(),
            "llama-test"
        );
        assert_eq!(
            std::fs::read_to_string(log).unwrap().lines().count(),
            1,
            "no fallback may launch"
        );
    }

    #[test]
    fn reload_gate_refuses_only_lifecycle_routes_and_names_the_reload() {
        let dir = TempDir::new("control-protocol");
        let path = dir.join("catalog.toml");
        std::fs::write(&path, CATALOG).unwrap();
        let supervisor = Arc::new(Mutex::new(Supervisor::new(
            crate::config::Config::load(&path).unwrap(),
            None,
        )));
        let context = test_context(Arc::clone(&supervisor), Some(path.clone()));
        // A probe lease makes any pending catalog un-installable.
        let lease = supervisor
            .lock_recover()
            .acquire_context_probe_lease()
            .unwrap();
        std::fs::write(&path, CATALOG.replace("context = 153600", "context = 4096")).unwrap();
        let (status, body) = dispatch(
            &context,
            "POST",
            "/context-probe/estimate",
            "{\"model\":\"llama-test\"}",
        );
        assert_ne!(status, 409, "{body}");
        assert!(!body.contains(LEASE_ERROR), "{body}");
        let (status, body) = dispatch(&context, "POST", "/switch", "{\"model\":\"llama-test\"}");
        assert_eq!(status, 409, "{body}");
        assert!(
            body.contains(&format!("config reload failed: {LEASE_ERROR}")),
            "{body}"
        );
        supervisor
            .lock_recover()
            .lease
            .release_context_probe_lease(&lease)
            .unwrap();
    }

    /// Covers the control plane's own lock sites; the exit watchdog and the
    /// performance collector have their own poisoned-mutex tests next to them.
    #[test]
    fn control_plane_mutations_tolerate_a_supervisor_poisoned_by_a_job() {
        let config = crate::config::parse_config(CATALOG).unwrap();
        let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
        let context = test_context(Arc::clone(&supervisor), None);
        let poisoner = Arc::clone(&supervisor);
        let (status, body) = context.control.submit(move || {
            let _guard = poisoner.lock_recover();
            panic!("holder panicked");
        });
        assert_eq!(status, 500, "{body}");
        assert!(supervisor.is_poisoned());
        let (status, body) = dispatch(&context, "POST", "/switch", "{\"model\":\"no-such\"}");
        assert_eq!(status, 400, "{body}");
        assert!(body.contains("unknown model"), "{body}");
        let (status, body) = dispatch(&context, "GET", "/status", "");
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["state"],
            "stopped"
        );
    }

    #[test]
    fn lease_routes_validate_their_bodies_and_know_their_leases() {
        let supervisor = Arc::new(Mutex::new(Supervisor::new(
            crate::config::parse_config(CATALOG).unwrap(),
            None,
        )));
        let context = test_context(Arc::clone(&supervisor), None);
        let (status, body) = dispatch(&context, "POST", "/lease", "{}");
        assert_eq!(status, 400, "{body}");
        let (status, body) = dispatch(
            &context,
            "POST",
            "/lease",
            &format!("{{\"holder\":\"render\",\"pid\":{}}}", std::process::id()),
        );
        assert_eq!(status, 200, "{body}");
        let grant: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(grant["ok"], true);
        assert_eq!(grant["freed_mib"], 0);
        let (status, _) = dispatch(
            &context,
            "POST",
            "/lease/release",
            "{\"lease_id\":\"nope\"}",
        );
        assert_eq!(status, 404);
        let release = format!(
            "{{\"lease_id\":\"{}\"}}",
            grant["lease_id"].as_str().unwrap()
        );
        let (status, body) = dispatch(&context, "POST", "/lease/release", &release);
        assert_eq!(status, 200, "{body}");
        let (status, body) = dispatch(&context, "POST", "/lease/revoke", "");
        assert_eq!(status, 200, "{body}");
    }

    #[test]
    fn error_replies_escape_error_messages() {
        let (status, body) = ControlError::Io(Cause::message("bad \"thing\"")).reply();

        assert_eq!(status, 500);
        assert_eq!(body, "{\"ok\":false,\"error\":\"bad \\\"thing\\\"\"}");
    }
}
