//! `POST /switch` and the memory preflight: the `override` key is a boolean or a `400` in the
//! existing error shape, every other key the route does not know is ignored, and a reply keeps its
//! shape when the preflight has nothing to say. The warning and the `409` of a block, which need a
//! memory the test chooses, are in `supervisor::tests::preflight`.
use super::{ConnectionContext, dispatch};
use crate::context_probe::ContextProbeManager;
use crate::control_plane::ControlPlane;
use crate::gpu::GpuCollector;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use crate::telemetry::RequestHistory;
use crate::testkit::TempDir;
use crate::testkit::backend::{config_with_fake_server, ready_script};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

fn context(temp: &TempDir) -> ConnectionContext {
    let config = config_with_fake_server(temp, &ready_script(&temp.join("launches.log")));
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let gpu = Arc::new(GpuCollector::new());
    let context_probe = Arc::new(ContextProbeManager::new(PathBuf::from(
        "unused-probe-output",
    )));
    let control = ControlPlane::start(
        Arc::clone(&supervisor),
        Arc::clone(&gpu),
        Arc::clone(&context_probe),
        None,
        Arc::new(AtomicBool::new(false)),
    );
    ConnectionContext {
        control,
        supervisor,
        request_history: Arc::new(Mutex::new(RequestHistory::new(8))),
        gpu,
        context_probe,
        config_path: None,
        last_model_file: None,
        shutdown_requested: None,
        terminal_output: false,
    }
}

#[test]
fn a_switch_override_that_is_not_a_boolean_is_a_400() {
    let temp = TempDir::new("switch-preflight-routes");
    let context = context(&temp);
    for shown in ["\"yes\"", "1", "null", "[true]"] {
        let body = format!(r#"{{"model":"dense-test","override":{shown}}}"#);
        assert_eq!(
            dispatch(&context, "POST", "/switch", &body),
            (
                400,
                r#"{"ok":false,"error":"switch override must be a boolean"}"#.to_owned()
            ),
            "{body}"
        );
    }
    assert_eq!(context.supervisor.lock_recover().current_pids().0, None);
}

#[test]
fn a_switch_reply_without_a_finding_has_the_keys_it_always_had() {
    let temp = TempDir::new("switch-preflight-routes");
    let context = context(&temp);

    // The host answers that it cannot read the card, so nothing is known and the model starts;
    // unknown keys (`args`) are ignored, and the override is accepted.
    let (status, body) = dispatch(
        &context,
        "POST",
        "/switch",
        r#"{"model":"dense-test","override":true,"args":["--bogus"]}"#,
    );

    assert_eq!(status, 200, "{body}");
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["ok"], true);
    assert_eq!(reply["active_model"], "dense-test");
    assert!(reply.get("preflight").is_none(), "{reply}");
    context.supervisor.lock_recover().unload_outcome().unwrap();
}
