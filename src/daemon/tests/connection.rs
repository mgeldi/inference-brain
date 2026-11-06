//! Connection handling over a socket pair: routes, request history, config reload, shutdown.
use super::{
    ControlState, post_to_context_probe, post_to_context_probe_with_config_path, stop_backends,
    test_config_with_fake_server_text,
};
use crate::config::{self, Config};
use crate::context_probe::ContextProbeManager;
use crate::control_plane;
use crate::control_protocol;
use crate::control_protocol::context::ConnectionContext;
use crate::daemon::connection::{
    handle_connection, handle_connection_with_shutdown, serve_connection, test_connection_context,
    test_connection_context_using,
};
use crate::daemon::connections::ConnectionTask;
use crate::gpu::GpuCollector;
use crate::platform::ipc::UnixStream;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use crate::telemetry::RequestHistory;
use crate::testkit::backend::{config_with_fake_server, ready_script};
use crate::testkit::{TempDir, wait_for_file_contains};
use crate::tui;
use crate::units::Port;
use std::fs;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn published_dashboard_survives_real_tui_ingestion_across_revisions() {
    let temp = TempDir::new("daemon");
    let supervisor = Arc::new(Mutex::new(Supervisor::new(
        config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
        None,
    )));
    let context = test_connection_context(
        Arc::clone(&supervisor),
        Arc::new(Mutex::new(RequestHistory::new(8))),
    );
    let stopped = context.control.read("/dashboard").unwrap().1;
    tui::validate_dashboard_telemetry(&stopped).unwrap();
    supervisor.lock_recover().start_fallback().unwrap();
    let mut revision = None;
    for _ in 0..3 {
        context.control.publish(&supervisor);
        let body = control_protocol::dispatch(&context, "GET", "/dashboard", "").1;
        tui::validate_dashboard_telemetry(&body).unwrap();
        let snapshot: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(snapshot["generation"].is_u64());
        assert_eq!(
            snapshot["generation"],
            snapshot["telemetry"]["lifecycle_generation"]
        );
        assert!(snapshot["context_probe"].is_object());
        assert!(snapshot.get("logs").is_none());
        assert!(snapshot.get("raw_logs").is_none());
        let next = snapshot["revision"].as_u64().unwrap();
        if let Some(previous) = revision {
            assert!(next > previous);
        }
        revision = Some(next);
    }
    supervisor.lock_recover().shutdown();
}

#[test]
fn queued_model_switch_is_cancelled_by_shutdown() {
    let temp = TempDir::new("daemon");
    let supervisor = Arc::new(Mutex::new(Supervisor::new(
        config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
        None,
    )));
    let shutdown = Arc::new(AtomicBool::new(false));
    let context = test_connection_context_using(
        Arc::clone(&supervisor),
        Arc::new(Mutex::new(RequestHistory::new(8))),
        Arc::new(GpuCollector::new()),
        Arc::new(ContextProbeManager::new(temp.join("probes"))),
        Some(shutdown),
    );
    let (release_tx, release_rx) = mpsc::channel();
    let (entered_tx, entered_rx) = mpsc::channel();
    let plane = Arc::clone(&context.control);
    let first = thread::spawn(move || {
        plane.submit(move || {
            entered_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
            (200, "{}".into())
        })
    });
    entered_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    let queued_context = context.clone();
    let next =
        thread::spawn(move || control_protocol::dispatch(&queued_context, "POST", "/restart", ""));
    assert_eq!(
        control_protocol::dispatch(&context, "POST", "/shutdown", "").0,
        200
    );
    release_tx.send(()).unwrap();
    assert_eq!(first.join().unwrap().0, 200);
    assert_eq!(next.join().unwrap().0, 503);
    assert_eq!(supervisor.lock_recover().current_pids().0, None);
}

#[test]
fn published_reads_and_shutdown_do_not_wait_for_lifecycle_work() {
    let temp = TempDir::new("daemon");
    let supervisor = Arc::new(Mutex::new(Supervisor::new(
        config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
        None,
    )));
    let shutdown = Arc::new(AtomicBool::new(false));
    let context = test_connection_context_using(
        Arc::clone(&supervisor),
        Arc::new(Mutex::new(RequestHistory::new(8))),
        Arc::new(GpuCollector::new()),
        Arc::new(ContextProbeManager::new(temp.join("probes"))),
        Some(Arc::clone(&shutdown)),
    );
    let (entered, ready) = std::sync::mpsc::channel();
    let plane = Arc::clone(&context.control);
    let operation = thread::spawn(move || {
        plane.submit(move || {
            let _guard = supervisor.lock_recover();
            entered.send(()).unwrap();
            thread::sleep(Duration::from_millis(300));
            (200, "{}".into())
        })
    });
    ready.recv_timeout(Duration::from_secs(1)).unwrap();
    let started = Instant::now();
    for path in [
        "/status",
        "/dashboard",
        "/models",
        "/runtime",
        "/events",
        "/stats",
        "/gpu",
        "/telemetry/history",
    ] {
        let (status, body) = control_protocol::dispatch(&context, "GET", path, "");
        assert_eq!(status, 200);
        assert!(serde_json::from_str::<serde_json::Value>(&body).is_ok());
    }
    assert_eq!(
        control_protocol::dispatch(&context, "POST", "/shutdown", "").0,
        200
    );
    assert!(shutdown.load(Ordering::SeqCst));
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "published reads waited on lifecycle lock"
    );
    assert_eq!(operation.join().unwrap().0, 200);
}

#[test]
fn invalid_disk_config_preserves_controls_and_exposes_reload_failure() {
    let temp = TempDir::new("daemon");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let mut context = test_connection_context(
        Arc::clone(&supervisor),
        Arc::new(Mutex::new(RequestHistory::new(8))),
    );
    let config_path = temp.join("broken.toml");
    fs::write(&config_path, "[settings\ndefault_model =").unwrap();
    context.config_path = Some(config_path.clone());
    context.control.set_config_path(Some(&config_path));
    for path in ["/restart", "/stop", "/fallback"] {
        let (status, body) = control_protocol::dispatch(&context, "POST", path, "");
        assert_eq!(status, 200, "{body}");
        assert!(supervisor.lock_recover().current_pids().0.is_some());
    }
    let body = context.control.read("/status").unwrap().1;
    let status: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(
        status["configuration"]["last_error"]
            .as_str()
            .unwrap()
            .contains("parse")
    );
    assert_eq!(status["state"], "running");
    stop_backends(&mut supervisor.lock_recover());
}

#[test]
fn unchanged_config_is_not_reparsed_and_valid_reload_recovers() {
    let temp = TempDir::new("daemon");
    let _artifacts = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let path = temp.join("catalog.toml");
    fs::write(&path, test_config_with_fake_server_text(&temp, 4096)).unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(
        Config::load(&path).unwrap(),
        None,
    )));
    let context = test_connection_context(
        Arc::clone(&supervisor),
        Arc::new(Mutex::new(RequestHistory::new(8))),
    );
    context.control.set_config_path(Some(&path));
    context.control.reload_config(&supervisor).unwrap();
    let generation = |body: String| {
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["configuration"]["generation"]
            .as_u64()
            .unwrap()
    };
    let first = generation(context.control.read("/status").unwrap().1);
    for _ in 0..5 {
        context.control.reload_config(&supervisor).unwrap();
    }
    assert_eq!(
        generation(context.control.read("/status").unwrap().1),
        first
    );
    fs::write(&path, "invalid = [").unwrap();
    context.control.reload_config(&supervisor).unwrap();
    assert_eq!(
        generation(context.control.read("/status").unwrap().1),
        first
    );
    fs::write(&path, test_config_with_fake_server_text(&temp, 8192)).unwrap();
    context.control.reload_config(&supervisor).unwrap();
    assert_eq!(
        generation(context.control.read("/status").unwrap().1),
        first + 1
    );
    assert_eq!(
        supervisor.lock_recover().config_snapshot().models[0].context,
        8192
    );
}

#[test]
fn handle_connection_records_request_history() {
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let (mut client, server) = UnixStream::pair().unwrap();

    client
        .write_all(b"GET /status HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    handle_connection(server, Arc::clone(&supervisor), Arc::clone(&requests), None).unwrap();

    let json = requests.lock_recover().json();
    assert!(json.contains("\"method\":\"GET\""));
    assert!(json.contains("\"path\":\"/status\""));
    assert!(json.contains("\"status\":200"));
}

#[test]
fn status_over_a_socket_pair_survives_a_poisoned_supervisor() {
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    // The socket path takes two locks: the supervisor and the request history.
    crate::testkit::poison(&supervisor);
    crate::testkit::poison(&requests);
    assert!(supervisor.is_poisoned() && requests.is_poisoned());
    let (mut client, server) = UnixStream::pair().unwrap();
    client
        .write_all(b"GET /status HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    handle_connection(server, Arc::clone(&supervisor), Arc::clone(&requests), None).unwrap();

    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains("\"state\""), "{response}");
    assert!(
        requests
            .lock_recover()
            .json()
            .contains("\"path\":\"/status\"")
    );
}

#[test]
fn handle_connection_skips_tui_polling_request_history() {
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let (mut client, server) = UnixStream::pair().unwrap();

    client
            .write_all(
                b"GET /status HTTP/1.1\r\nX-Inference-Brain-Client: tui-poll\r\nContent-Length: 0\r\n\r\n",
            )
            .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    handle_connection(server, Arc::clone(&supervisor), Arc::clone(&requests), None).unwrap();

    assert_eq!(requests.lock_recover().json(), "{\"requests\":[]}");
}

#[test]
fn handle_connection_telemetry_is_always_200_and_internal_poll_is_not_recorded() {
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let (mut client, server) = UnixStream::pair().unwrap();

    client
            .write_all(
                b"GET /telemetry HTTP/1.1\r\nX-Inference-Brain-Client: tui-poll\r\nContent-Length: 0\r\n\r\n",
            )
            .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    handle_connection(server, Arc::clone(&supervisor), Arc::clone(&requests), None).unwrap();

    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(response.contains("\"available\":false"), "{response}");
    assert!(response.contains("\"stale\":false"), "{response}");
    assert!(
        response.contains("\"code\":\"model_not_running\""),
        "{response}"
    );
    assert_eq!(requests.lock_recover().json(), "{\"requests\":[]}");
}

#[test]
fn handle_connection_serves_raw_logs() {
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    supervisor
        .lock_recover()
        .record_model_stderr_line_for_test("raw line");
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let (mut client, server) = UnixStream::pair().unwrap();

    client
            .write_all(
                b"GET /logs HTTP/1.1\r\nX-Inference-Brain-Client: tui-poll\r\nContent-Length: 0\r\n\r\n",
            )
            .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    handle_connection(server, Arc::clone(&supervisor), Arc::clone(&requests), None).unwrap();

    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains("\"stream\":\"stderr\""));
    assert!(response.contains("\"text\":\"raw line\""));

    let history = requests.lock_recover().json();
    assert_eq!(history, "{\"requests\":[]}");
}

#[test]
fn handle_connection_serves_gpu_snapshot_without_request_history_pollution() {
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let gpu = Arc::new(crate::gpu::GpuCollector::new());
    let (mut client, server) = UnixStream::pair().unwrap();

    client
        .write_all(
            b"GET /gpu HTTP/1.1\r\nX-Inference-Brain-Client: tui-poll\r\nContent-Length: 0\r\n\r\n",
        )
        .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    let context = test_connection_context_using(
        Arc::clone(&supervisor),
        Arc::clone(&requests),
        Arc::clone(&gpu),
        Arc::new(ContextProbeManager::new(PathBuf::from("benchmark-results"))),
        None,
    );
    serve_connection(server, &context).unwrap();

    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains("\"available\":"));
    assert_eq!(requests.lock_recover().json(), "{\"requests\":[]}");
}

#[test]
fn handle_connection_serves_context_probe_status_without_request_history_pollution() {
    let temp = TempDir::new("daemon");
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let gpu = Arc::new(crate::gpu::GpuCollector::new());
    let context_probe = Arc::new(
        crate::context_probe::ContextProbeManager::new_with_timeouts(
            temp.join("benchmark-results"),
            Duration::from_millis(50),
            Duration::from_millis(50),
        ),
    );
    let (mut client, server) = UnixStream::pair().unwrap();

    client
            .write_all(
                b"GET /context-probe HTTP/1.1\r\nX-Inference-Brain-Client: tui-poll\r\nContent-Length: 0\r\n\r\n",
            )
            .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    let context = test_connection_context_using(
        Arc::clone(&supervisor),
        Arc::clone(&requests),
        Arc::clone(&gpu),
        Arc::clone(&context_probe),
        None,
    );
    serve_connection(server, &context).unwrap();

    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains(r#""active":null"#));
    assert_eq!(requests.lock_recover().json(), "{\"requests\":[]}");
}

#[test]
fn handle_connection_estimates_context_probe_for_selected_model() {
    let temp = TempDir::new("daemon");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let gpu = Arc::new(crate::gpu::GpuCollector::new());
    let context_probe = Arc::new(
        crate::context_probe::ContextProbeManager::new_with_timeouts(
            temp.join("benchmark-results"),
            Duration::from_millis(50),
            Duration::from_millis(50),
        ),
    );
    let (mut client, server) = UnixStream::pair().unwrap();
    let body = r#"{"model":"moe-test","preset":"balanced"}"#;
    let request = format!(
        "POST /context-probe/estimate HTTP/1.1\r\nX-Inference-Brain-Client: tui-poll\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );

    client.write_all(request.as_bytes()).unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    let context = test_connection_context_using(
        Arc::clone(&supervisor),
        Arc::clone(&requests),
        Arc::clone(&gpu),
        Arc::clone(&context_probe),
        None,
    );
    serve_connection(server, &context).unwrap();

    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains(r#""ok":true"#));
    assert!(response.contains(r#""model":"moe-test""#));
    assert!(response.contains(r#""estimated_context":"#));
    assert_eq!(requests.lock_recover().json(), "{\"requests\":[]}");
}

#[test]
fn handle_connection_rejects_second_context_probe_start() {
    let temp = TempDir::new("daemon");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let gpu = Arc::new(crate::gpu::GpuCollector::new());
    let context_probe = Arc::new(
        crate::context_probe::ContextProbeManager::new_with_timeouts(
            temp.join("benchmark-results"),
            Duration::from_millis(200),
            Duration::from_millis(50),
        ),
    );
    let body = r#"{"model":"moe-test","preset":"balanced","profile":"quick"}"#;

    let first = post_to_context_probe(
        ControlState {
            supervisor: Arc::clone(&supervisor),
            requests: Arc::clone(&requests),
            gpu: Arc::clone(&gpu),
            context_probe: Arc::clone(&context_probe),
        },
        "/context-probe/start",
        body,
    );
    let second = post_to_context_probe(
        ControlState {
            supervisor: Arc::clone(&supervisor),
            requests: Arc::clone(&requests),
            gpu: Arc::clone(&gpu),
            context_probe: Arc::clone(&context_probe),
        },
        "/context-probe/start",
        body,
    );

    assert!(first.contains(r#""ok":true"#));
    assert!(second.contains("context probe already active"));
    // The first probe's worker is still launching servers and writing results into `temp`:
    // stop and join it before the directory goes.
    context_probe.shutdown().unwrap();
}

#[test]
fn handle_connection_rejects_ninfer_context_probe_without_stopping_primary() {
    let temp = TempDir::new("daemon");
    let command_log = temp.join("fake-ninfer.log");
    let mut config = config_with_fake_server(
        &temp,
        &format!(
            "#!/usr/bin/env bash\necho fake-ninfer \"$@\" >> {}\nsleep 60\n",
            command_log.display()
        ),
    );
    config.settings.default_port = Port::from(crate::test_ports::reserve_port());
    let fake_program = config.backends["llama-cpp"].program.clone();
    config.backends.get_mut("ninfer").unwrap().program = fake_program;
    let default_key = config.default_model().unwrap().key.clone();
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == default_key)
        .unwrap();
    model.backend_kind = crate::backend_kind::BackendKind::NInfer;
    model.backend_runtime = "ninfer".to_string();
    model.backend = "NInfer test".to_string();
    model.args.clear();
    let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output(
        config, None, false,
    )));
    supervisor.lock_recover().start_fallback().unwrap();
    wait_for_file_contains(&command_log, "fake-ninfer");
    let before_pid = supervisor.lock_recover().current_pids().0;
    let manager = Arc::new(ContextProbeManager::new_with_timeouts(
        temp.join("benchmark-results"),
        Duration::from_millis(20),
        Duration::from_millis(20),
    ));

    let response = post_to_context_probe(
        ControlState {
            supervisor: Arc::clone(&supervisor),
            requests: Arc::new(Mutex::new(RequestHistory::new(8))),
            gpu: Arc::new(GpuCollector::new()),
            context_probe: Arc::clone(&manager),
        },
        "/context-probe/start",
        &format!(r#"{{"model":"{default_key}","preset":"balanced","profile":"quick"}}"#),
    );

    if !response.contains("HTTP/1.1 409 Conflict") {
        manager.cancel_json();
    }
    assert!(response.contains("HTTP/1.1 409 Conflict"), "{response}");
    assert!(
        response.contains("backend `ninfer` does not provide GGUF context probing"),
        "{response}"
    );
    assert!(manager.status_json().contains(r#""active":null"#));
    assert_eq!(supervisor.lock_recover().current_pids().0, before_pid);
    stop_backends(&mut supervisor.lock_recover());
}

#[test]
fn handle_connection_applies_context_probe_recommendation_to_config() {
    let temp = TempDir::new("daemon");
    let config_path = temp.join("models.toml");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    fs::write(
        &config_path,
        test_config_with_fake_server_text(&temp, 200_000),
    )
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let gpu = Arc::new(crate::gpu::GpuCollector::new());
    let context_probe = Arc::new(
        crate::context_probe::ContextProbeManager::new_with_timeouts(
            temp.join("benchmark-results"),
            Duration::from_millis(50),
            Duration::from_millis(50),
        ),
    );
    context_probe.record_last_result_for_test("moe-test", Some(73_728));

    let response = post_to_context_probe_with_config_path(
        ControlState {
            supervisor: Arc::clone(&supervisor),
            requests: Arc::clone(&requests),
            gpu: Arc::clone(&gpu),
            context_probe: Arc::clone(&context_probe),
        },
        Some(config_path.clone()),
        "/context-probe/apply",
        "",
    );

    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains(r#""applied_context":73728"#));
    assert!(
        fs::read_to_string(&config_path)
            .unwrap()
            .contains("context = 73728")
    );
}

#[test]
fn stats_endpoint_reloads_default_profiles_without_a_models_client() {
    let temp = TempDir::new("daemon");
    let _fake_server = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let config_path = temp.join("models.toml");
    fs::write(
        &config_path,
        test_config_with_fake_server_text(&temp, 65_536),
    )
    .unwrap();
    let config = Config::load(&config_path).unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let initial: serde_json::Value =
        serde_json::from_str(&supervisor.lock_recover().stats_json()).unwrap();
    fs::write(
        &config_path,
        test_config_with_fake_server_text(&temp, 200_000),
    )
    .unwrap();
    let gpu = Arc::new(GpuCollector::new());
    let context_probe = Arc::new(ContextProbeManager::new(temp.join("probes")));
    let control = control_plane::ControlPlane::start(
        Arc::clone(&supervisor),
        Arc::clone(&gpu),
        Arc::clone(&context_probe),
        Some(config_path.clone()),
        Arc::new(AtomicBool::new(false)),
    );
    let context = ConnectionContext {
        control,
        supervisor,
        request_history: Arc::new(Mutex::new(RequestHistory::new(8))),
        gpu,
        context_probe,
        config_path: Some(config_path),
        last_model_file: None,
        shutdown_requested: None,
        terminal_output: false,
    };
    let (mut client, server) = UnixStream::pair().unwrap();
    client
        .write_all(b"GET /stats HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    client.shutdown(Shutdown::Write).unwrap();
    serve_connection(server, &context).unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200 OK"));
    let actual: serde_json::Value =
        serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_ne!(
        actual["models"][0]["profile"]["id"],
        initial["models"][0]["profile"]["id"]
    );
    assert!(
        actual["models"][0]["profile"]["label"]
            .as_str()
            .unwrap()
            .contains("ctx 200000")
    );
    assert_eq!(
        actual["models"][0]["profile"]["source"],
        "configured-default"
    );
}

#[test]
fn handle_connection_restart_reloads_config_path_before_launching() {
    let temp = TempDir::new("daemon");
    let config_path = temp.join("models.toml");
    let _fake_server = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    fs::write(
        &config_path,
        test_config_with_fake_server_text(&temp, 65_536),
    )
    .unwrap();
    let config = Config::load(&config_path).unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    supervisor.lock_recover().start_fallback().unwrap();
    wait_for_file_contains(&temp.join("fake.log"), "-c 65536");

    fs::write(
        &config_path,
        test_config_with_fake_server_text(&temp, 200_000),
    )
    .unwrap();
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let gpu = Arc::new(crate::gpu::GpuCollector::new());
    let context_probe = Arc::new(
        crate::context_probe::ContextProbeManager::new_with_timeouts(
            temp.join("benchmark-results"),
            Duration::from_millis(50),
            Duration::from_millis(50),
        ),
    );

    let response = post_to_context_probe_with_config_path(
        ControlState {
            supervisor: Arc::clone(&supervisor),
            requests: Arc::clone(&requests),
            gpu: Arc::clone(&gpu),
            context_probe: Arc::clone(&context_probe),
        },
        Some(config_path),
        "/restart",
        "",
    );

    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains(r#""ok":true"#));
    wait_for_file_contains(&temp.join("fake.log"), "-c 200000");
    stop_backends(&mut supervisor.lock_recover());
}

#[test]
fn handle_connection_rejects_changed_config_reload_while_probe_lease_is_active() {
    let temp = TempDir::new("daemon");
    let config_path = temp.join("models.toml");
    let _fake_server = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    fs::write(
        &config_path,
        test_config_with_fake_server_text(&temp, 65_536),
    )
    .unwrap();
    let config = Config::load(&config_path).unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    supervisor.lock_recover().start_fallback().unwrap();
    let before_pid = supervisor.lock_recover().current_pids().0;
    let lease = supervisor
        .lock_recover()
        .acquire_context_probe_lease()
        .unwrap();
    fs::write(
        &config_path,
        test_config_with_fake_server_text(&temp, 200_000),
    )
    .unwrap();

    let response = post_to_context_probe_with_config_path(
        ControlState {
            supervisor: Arc::clone(&supervisor),
            requests: Arc::new(Mutex::new(RequestHistory::new(8))),
            gpu: Arc::new(GpuCollector::new()),
            context_probe: Arc::new(ContextProbeManager::new_with_timeouts(
                temp.join("benchmark-results"),
                Duration::from_millis(50),
                Duration::from_millis(50),
            )),
        },
        Some(config_path),
        "/restart",
        "",
    );

    assert!(response.contains("HTTP/1.1 409 Conflict"), "{response}");
    assert!(
        response.contains("primary lifecycle is reserved by an active context probe"),
        "{response}"
    );
    let mut supervisor = supervisor.lock_recover();
    assert_eq!(supervisor.current_pids().0, before_pid);
    assert_eq!(
        supervisor
            .config_snapshot()
            .default_model()
            .unwrap()
            .context,
        65_536
    );
    supervisor
        .lease
        .release_context_probe_lease(&lease)
        .unwrap();
    stop_backends(&mut supervisor);
}

#[test]
fn handle_connection_shutdown_sets_daemon_exit_flag() {
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let shutdown = Arc::new(AtomicBool::new(false));
    let (mut client, server) = UnixStream::pair().unwrap();

    client
        .write_all(b"POST /shutdown HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    handle_connection_with_shutdown(
        server,
        Arc::clone(&supervisor),
        Arc::clone(&requests),
        None,
        Some(Arc::clone(&shutdown)),
    )
    .unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();

    assert!(shutdown.load(Ordering::SeqCst));
    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.ends_with("{\"ok\":true}"));
}

#[test]
fn connection_task_reports_thread_spawn_failure() {
    let (server, _client) = UnixStream::pair().unwrap();
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let context = Arc::new(test_connection_context(
        supervisor,
        Arc::new(Mutex::new(RequestHistory::new(10))),
    ));

    let result = ConnectionTask::spawn_with(server, context, |_| -> std::io::Result<_> {
        Err(std::io::Error::other("injected thread limit"))
    });

    let error = match result {
        Ok(task) => {
            task.disconnect();
            task.join();
            panic!("injected spawn failure unexpectedly created a connection task");
        }
        Err(error) => error,
    };
    assert!(
        error
            .to_string()
            .contains("spawn control connection handler"),
        "{error}"
    );
    assert!(
        error.to_string().contains("injected thread limit"),
        "{error}"
    );
}

#[test]
fn handle_connection_posts_mode_request() {
    let temp = TempDir::new("daemon");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    supervisor.lock_recover().start_fallback().unwrap();
    wait_for_file_contains(&temp.join("fake.log"), "--port 0");
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let (mut client, server_stream) = UnixStream::pair().unwrap();
    let body = r#"{"mode":"instruct"}"#;
    let request = format!(
        "POST /mode HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );

    client.write_all(request.as_bytes()).unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    handle_connection(
        server_stream,
        Arc::clone(&supervisor),
        Arc::clone(&requests),
        None,
    )
    .unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();

    assert!(response.contains(r#"{"ok":true}"#));
    wait_for_file_contains(&temp.join("fake.log"), "--reasoning off");
    let runtime = supervisor.lock_recover().runtime_json("[]", None);
    assert!(runtime.contains(r#""mode":"instruct""#));
    stop_backends(&mut supervisor.lock_recover());
}

#[test]
fn handle_connection_rejects_invalid_mode_body_with_json_error() {
    let temp = TempDir::new("daemon");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    supervisor.lock_recover().start_fallback().unwrap();
    wait_for_file_contains(&temp.join("fake.log"), "--port 0");
    let before_pid = supervisor.lock_recover().current_pids().0;
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let (mut client, server_stream) = UnixStream::pair().unwrap();
    let body = r#"{"mode":"manual","params":{"temperature":0.5,"rope_scale":2}}"#;
    let request = format!(
        "POST /mode HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );

    client.write_all(request.as_bytes()).unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    handle_connection(
        server_stream,
        Arc::clone(&supervisor),
        Arc::clone(&requests),
        None,
    )
    .unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();

    assert!(response.contains("HTTP/1.1 400 Bad Request"));
    assert!(response.contains(r#""ok":false"#));
    assert!(response.contains("unsupported manual mode parameter"));
    assert_eq!(supervisor.lock_recover().current_pids().0, before_pid);
    stop_backends(&mut supervisor.lock_recover());
}

#[test]
fn handle_connection_remembers_successful_switch() {
    let temp = TempDir::new("daemon");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let last_model = temp.join("last-model");
    let (mut client, server) = UnixStream::pair().unwrap();
    let body = "{\"model\":\"dense-test\",\"preset\":\"fast\"}";
    let raw_request = format!(
        "POST /switch HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );

    client.write_all(raw_request.as_bytes()).unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    handle_connection(
        server,
        Arc::clone(&supervisor),
        Arc::clone(&requests),
        Some(last_model.clone()),
    )
    .unwrap();

    assert_eq!(fs::read_to_string(last_model).unwrap(), "dense-test\n");
    let json = requests.lock_recover().json();
    assert!(json.contains("\"method\":\"POST\""));
    assert!(json.contains("\"path\":\"/switch\""));
    assert!(json.contains("\"status\":200"));
    stop_backends(&mut supervisor.lock_recover());
}

#[test]
fn handle_connection_does_not_remember_failed_switch_that_falls_back() {
    let temp = TempDir::new("daemon");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let last_model = temp.join("last-model");
    let (mut client, server) = UnixStream::pair().unwrap();
    let body = "{\"model\":\"not-a-configured-brain\",\"preset\":\"fast\"}";
    let raw_request = format!(
        "POST /switch HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );

    client.write_all(raw_request.as_bytes()).unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    handle_connection(
        server,
        Arc::clone(&supervisor),
        Arc::clone(&requests),
        Some(last_model.clone()),
    )
    .unwrap();

    assert!(!last_model.exists());
    stop_backends(&mut supervisor.lock_recover());
}

/// The desktop shell's poll tag: answered like `tui-poll` and kept out of the request history,
/// because a window that asks every second is not a thing a person did.
#[test]
fn handle_connection_skips_gui_polling_request_history() {
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let (mut client, server) = UnixStream::pair().unwrap();

    client
            .write_all(
                b"GET /status HTTP/1.1\r\nX-Inference-Brain-Client: gui-poll\r\nContent-Length: 0\r\n\r\n",
            )
            .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    handle_connection(server, Arc::clone(&supervisor), Arc::clone(&requests), None).unwrap();

    assert_eq!(requests.lock_recover().json(), "{\"requests\":[]}");
}

/// The two poll tags are a list, not a prefix: a client that names itself anything else is
/// recorded, so a tag cannot be invented at the door.
#[test]
fn handle_connection_records_a_client_tag_that_is_not_a_poll() {
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let (mut client, server) = UnixStream::pair().unwrap();

    client
            .write_all(
                b"GET /status HTTP/1.1\r\nX-Inference-Brain-Client: gui-poller\r\nContent-Length: 0\r\n\r\n",
            )
            .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    handle_connection(server, Arc::clone(&supervisor), Arc::clone(&requests), None).unwrap();

    assert!(
        requests
            .lock_recover()
            .json()
            .contains("\"path\":\"/status\""),
        "an unknown tag is recorded like no tag: {}",
        requests.lock_recover().json()
    );
}
