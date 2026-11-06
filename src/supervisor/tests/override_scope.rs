//! `"override": true` of `POST /switch` lifts the memory preflight and nothing else (T-09P): the
//! window's "Start anyway" sends it, so a request that is refused for any other reason must stay
//! refused with it. The refusal of the preflight itself, and the start that overrides it, are in
//! `tests/preflight.rs`; here the override is set where another gate holds.
//!
//! Every case goes through the route (`control_protocol::dispatch`, the code that reads the
//! `override` key of the body and hands it to the preflight), not through the helpers the route
//! calls: a later edit of the route that sent the key somewhere else would otherwise leave these
//! tests green.
use super::preflight::{
    TARGET, TIB, holds_unknown, host_says, start_serving, supervisor, tiny, unload,
};
use super::*;
use crate::context_probe::ContextProbeManager;
use crate::control_plane::ControlPlane;
use crate::control_protocol::context::ConnectionContext;
use crate::control_protocol::dispatch;
use crate::gpu::GpuCollector;
use crate::sync::LockExt;
use crate::telemetry::RequestHistory;
use serde_json::Value;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

/// The daemon's connection state around `supervisor`, as a handler thread has it.
fn context(supervisor: &Arc<Mutex<Supervisor>>) -> ConnectionContext {
    let gpu = Arc::new(GpuCollector::new());
    let context_probe = Arc::new(ContextProbeManager::new(PathBuf::from(
        "unused-probe-output",
    )));
    let control = ControlPlane::start(
        Arc::clone(supervisor),
        Arc::clone(&gpu),
        Arc::clone(&context_probe),
        None,
        Arc::new(AtomicBool::new(false)),
    );
    ConnectionContext {
        control,
        supervisor: Arc::clone(supervisor),
        request_history: Arc::new(Mutex::new(RequestHistory::new(8))),
        gpu,
        context_probe,
        config_path: None,
        last_model_file: None,
        shutdown_requested: None,
        terminal_output: false,
    }
}

/// `POST /switch` with the window's "Start anyway" body.
fn switch_anyway(context: &ConnectionContext, model: &str) -> (u16, String) {
    let body = format!(r#"{{"model":"{model}","override":true}}"#);
    dispatch(context, "POST", "/switch", &body)
}

#[test]
fn an_override_does_not_lift_the_gpu_lease() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output(
        config_with_fake_server(&temp, &ready_script(&log)),
        None,
        false,
    )));
    let context = context(&supervisor);
    supervisor.lock_recover().start_fallback().unwrap();
    wait_for_launches(&log, 1);
    supervisor
        .lock_recover()
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    let serving = supervisor.lock_recover().current_pids();

    let (status, body) = switch_anyway(&context, TARGET);

    // The lifecycle refuses before the preflight is even asked, so the override has nothing to lift.
    assert_eq!(status, 409, "{body}");
    assert!(!body.contains("preflight"), "{body}");
    assert_eq!(supervisor.lock_recover().current_pids(), serving);
    assert_eq!(launches(&log), 1, "nothing was started");
}

#[test]
fn an_override_does_not_make_an_unknown_model_start() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output(
        config_with_fake_server(&temp, &ready_script(&log)),
        None,
        false,
    )));
    let context = context(&supervisor);

    let (status, body) = switch_anyway(&context, "no-such-model");

    assert_eq!(status, 400, "{body}");
    assert!(!body.contains("preflight"), "{body}");
    assert_eq!(launches(&log), 0, "nothing was started");
}

#[test]
fn the_route_hands_the_override_key_to_the_preflight() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let supervisor = Arc::new(supervisor(&temp, &log, 0, TIB));
    let context = context(&supervisor);
    let serving = start_serving(&supervisor, &log);
    host_says(&supervisor, tiny, holds_unknown);

    // Without the key the block refuses, and the model that served keeps serving.
    let (status, body) = dispatch(
        &context,
        "POST",
        "/switch",
        &format!(r#"{{"model":"{TARGET}"}}"#),
    );
    assert_eq!(status, 409, "{body}");
    let refusal: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(refusal["error_code"], "preflight_blocked", "{body}");
    assert_eq!(supervisor.lock_recover().current_pids().0, Some(serving));
    assert_eq!(launches(&log), 1);

    // With the key the same request starts the model, and the reply still says what was overridden.
    let (status, body) = switch_anyway(&context, TARGET);
    assert_eq!(status, 200, "{body}");
    let started: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(started["active_model"], TARGET, "{body}");
    assert!(
        started["preflight"]
            .as_str()
            .is_some_and(|line| line.ends_with("the request overrode it")),
        "{body}"
    );
    assert_ne!(supervisor.lock_recover().current_pids().0, Some(serving));
    assert_eq!(
        supervisor.lock_recover().primary.model.as_deref(),
        Some(TARGET)
    );
    unload(&supervisor);
}
