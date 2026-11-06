//! A body the route cannot read is refused with the words of `protocol::requests`, in the status
//! of its route: `/mode` and the estimate answer `400`, a probe that cannot start answers `409`
//! (the category of the route, not of the message).
use super::{ConnectionContext, dispatch};
use crate::context_probe::ContextProbeManager;
use crate::control_plane::ControlPlane;
use crate::gpu::GpuCollector;
use crate::supervisor::Supervisor;
use crate::telemetry::RequestHistory;
use crate::testkit::TempDir;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");

fn context() -> ConnectionContext {
    let supervisor = Arc::new(Mutex::new(Supervisor::new(
        crate::config::parse_config(CATALOG).unwrap(),
        None,
    )));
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

fn refusal(error: &str) -> String {
    format!(r#"{{"ok":false,"error":"{error}"}}"#)
}

#[test]
fn the_mode_route_refuses_a_body_it_cannot_read_with_a_400() {
    let _temp = TempDir::new("mode-route-bodies");
    let context = context();
    for (body, error) in [
        ("{}", "mode body needs string field `mode`"),
        (
            r#"{"mode":"manual"}"#,
            "manual mode needs object field `params`",
        ),
        (
            r#"{"mode":"coding","params":{}}"#,
            "preset mode requests must not include manual params",
        ),
        (
            r#"{"mode":"coding","preserve_thinking":"yes"}"#,
            "preset mode `preserve_thinking` must be boolean",
        ),
        (
            r#"{"mode":"bogus"}"#,
            "unknown mode `bogus`; expected fast, coding, thinking, deep, instruct, or manual",
        ),
        (
            r#"{"mode":"manual","params":{"nope":1}}"#,
            "unsupported manual mode parameter `nope`",
        ),
    ] {
        assert_eq!(
            dispatch(&context, "POST", "/mode", body),
            (400, refusal(error)),
            "{body}"
        );
    }
}

#[test]
fn the_context_probe_routes_refuse_a_body_they_cannot_read_in_the_status_of_the_route() {
    let _temp = TempDir::new("probe-route-bodies");
    let context = context();
    for (body, error) in [
        ("{}", "context probe request needs model"),
        (
            r#"{"model":"m","profile":"slow"}"#,
            "context probe profile must be quick or deep",
        ),
    ] {
        assert_eq!(
            dispatch(&context, "POST", "/context-probe/estimate", body),
            (400, refusal(error)),
            "estimate {body}"
        );
        assert_eq!(
            dispatch(&context, "POST", "/context-probe/start", body),
            (409, refusal(error)),
            "start {body}"
        );
    }
    let (status, reply) = dispatch(&context, "POST", "/context-probe/estimate", "{");
    assert_eq!(status, 400, "{reply}");
    assert!(reply.contains("invalid JSON: "), "{reply}");
    let (status, reply) = dispatch(&context, "POST", "/context-probe/start", "{");
    assert_eq!(status, 409, "{reply}");
    assert!(reply.contains("invalid JSON: "), "{reply}");
}
