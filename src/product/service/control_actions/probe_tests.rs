//! The three typed actions of the context probe against a fake supervisor on a Unix socket: the
//! route and the body each one writes (the preset is passed on), the lifecycle permission they ask
//! for, and that they run under the operations lock like every other lifecycle request.
use super::*;
use crate::http_lite::fake_daemon_tests::{OK_EMPTY, serve_reply, serve_with};
use crate::product::{ProductAction, ProductPaths, ProductService};
use crate::testkit::TempDir;
use std::io::{Read, Write};
use std::thread::JoinHandle;

/// A service whose supervisor socket is `socket`.
fn service_on(tmp: &TempDir, socket: std::path::PathBuf) -> ProductService {
    let mut paths = ProductPaths::from_root(tmp.join("app"));
    paths.socket = socket;
    ProductService::open(paths, "unused-control-binary".into()).unwrap()
}

fn run(service: &ProductService, command: ControlAction) -> ActionResult {
    let job = service.inner.jobs.create("probe", service_log(service));
    service.run_action(ProductAction::Control { command }, &job)
}

fn service_log(service: &ProductService) -> std::path::PathBuf {
    service.inner.paths.root.join("probe-job.log")
}

fn sent(server: JoinHandle<Vec<u8>>) -> (String, Value) {
    let text = String::from_utf8(server.join().unwrap()).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let line = head.lines().next().unwrap().to_owned();
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(body).unwrap()
    };
    (line, body)
}

#[test]
fn an_estimate_posts_the_model_and_its_preset_and_no_profile() {
    let tmp = TempDir::new("probe-action-estimate");
    let (socket, server) = serve_reply(&tmp, OK_EMPTY);
    let service = service_on(&tmp, socket);

    let (_, message) = run(
        &service,
        ControlAction::ContextProbe(ProbeCommand::Estimate {
            model: "alpha".into(),
            preset: "fast".into(),
        }),
    )
    .unwrap();

    let (line, body) = sent(server);
    assert_eq!(line, "POST /context-probe/estimate HTTP/1.1");
    assert_eq!(body, json!({"model": "alpha", "preset": "fast"}));
    assert_eq!(message, "Context estimate requested");
}

#[test]
fn a_start_posts_the_depth_as_the_profile_the_daemon_reads() {
    for (depth, word) in [(ProbeDepth::Quick, "quick"), (ProbeDepth::Deep, "deep")] {
        let tmp = TempDir::new("probe-action-start");
        let (socket, server) = serve_reply(&tmp, OK_EMPTY);
        let service = service_on(&tmp, socket);

        run(
            &service,
            ControlAction::ContextProbe(ProbeCommand::Start {
                model: "alpha".into(),
                preset: "balanced".into(),
                depth,
            }),
        )
        .unwrap();

        let (line, body) = sent(server);
        assert_eq!(line, "POST /context-probe/start HTTP/1.1");
        assert_eq!(
            body,
            json!({"model": "alpha", "preset": "balanced", "profile": word})
        );
        // The daemon's own parser reads what the product service wrote.
        let parsed = ProbeRequest::parse(&body.to_string()).unwrap();
        assert_eq!(parsed.preset, "balanced");
        assert_eq!(parsed.profile.map(|profile| profile.as_str()), Some(word));
    }
}

#[test]
fn a_cancel_posts_to_its_route_with_no_body() {
    let tmp = TempDir::new("probe-action-cancel");
    let (socket, server) = serve_reply(&tmp, OK_EMPTY);
    let service = service_on(&tmp, socket);

    run(&service, ControlAction::ContextProbe(ProbeCommand::Cancel)).unwrap();

    let (line, body) = sent(server);
    assert_eq!(line, "POST /context-probe/cancel HTTP/1.1");
    assert_eq!(body, Value::Null);
}

#[test]
fn a_daemon_the_window_may_only_read_is_not_asked_to_probe() {
    let tmp = TempDir::new("probe-action-readonly");
    // Nothing listens: a request that went out would fail on the connect, not on the permission.
    let service = service_on(&tmp, tmp.join("nobody.sock"));
    // A daemon that answered a status and is not ours, attached read-only.
    service.inner.snapshot.lock_recover().status = Some(json!({}));
    service.update_ownership(SupervisorLink::Attached {
        lifecycle_allowed: false,
    });

    for command in [
        ControlAction::ContextProbe(ProbeCommand::Estimate {
            model: "alpha".into(),
            preset: "balanced".into(),
        }),
        ControlAction::ContextProbe(ProbeCommand::Start {
            model: "alpha".into(),
            preset: "balanced".into(),
            depth: ProbeDepth::Quick,
        }),
        ControlAction::ContextProbe(ProbeCommand::Cancel),
    ] {
        let refused = run(&service, command).unwrap_err();
        assert!(
            matches!(refused, ProductError::ExternallyOwned),
            "{refused:?}"
        );
    }
}

#[test]
fn a_probe_action_runs_under_the_operations_lock() {
    let tmp = TempDir::new("probe-action-lock");
    let service = service_on(&tmp, tmp.join("daemon.sock"));
    // The fake daemon asks, while it holds the request, whether the lock is taken.
    let (socket, server) = serve_with(&tmp, {
        let service = service.clone();
        move |mut stream| {
            let mut request = Vec::new();
            stream.read_to_end(&mut request).unwrap();
            let taken = service.inner.operation_lock.try_lock_recover().is_none();
            stream.write_all(OK_EMPTY).unwrap();
            taken
        }
    });
    assert_eq!(socket, service.inner.paths.socket);

    run(&service, ControlAction::ContextProbe(ProbeCommand::Cancel)).unwrap();

    assert!(
        server.join().unwrap(),
        "the request went out with the operations lock held"
    );
    assert!(
        service.inner.operation_lock.try_lock_recover().is_some(),
        "and the lock is free again afterwards"
    );
}
