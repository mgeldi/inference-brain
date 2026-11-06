//! Slots, runtime and telemetry reads, and the background performance collector.
use crate::config;
use crate::context_probe::runtime_slots_snapshot;
use crate::daemon::connection::handle_connection;
use crate::daemon::sampler::{
    observe_performance, runtime_response, slots_response, spawn_performance_collector,
    telemetry_response,
};
use crate::launch::LaunchRequest;
use crate::platform::ipc::UnixStream;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use crate::telemetry::{EventKind, RequestHistory};
use crate::testkit::backend::{config_with_fake_server, ready_script};
use crate::testkit::{PATIENCE, TempDir, http_ok, serve_once, wait_for, wait_until};
use crate::units::Port;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

#[test]
fn performance_collector_observes_after_a_job_poisoned_the_supervisor() {
    let temp = TempDir::new("daemon");
    let supervisor = Arc::new(Mutex::new(Supervisor::new(
        config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
        None,
    )));
    crate::testkit::poison(&supervisor);
    assert!(supervisor.is_poisoned());

    let snapshot = observe_performance(&supervisor);
    assert!(!snapshot.available, "nothing is running");
    let shutdown = Arc::new(AtomicBool::new(false));
    let collector = spawn_performance_collector(
        Arc::clone(&supervisor),
        Arc::clone(&shutdown),
        Duration::from_millis(10),
    );
    // negative assertion: bounded observation window
    thread::sleep(Duration::from_millis(50));
    assert!(
        !collector.is_finished(),
        "collector thread died on the poisoned mutex"
    );
    shutdown.store(true, Ordering::SeqCst);
    collector.join().unwrap();
}

#[test]
fn background_history_collects_without_telemetry_clients_and_shares_cached_poll() {
    let temp = TempDir::new("daemon");
    // A pool port, kept: the launch binds it first (a probe that answers `PortUnavailable` for
    // `EADDRINUSE`), and the number goes into the command line of the backend it starts.
    let port = crate::test_ports::reserve_port();
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.default_port = Port::from(port);
    let model = config
        .model(&config.settings.default_model)
        .unwrap()
        .key
        .clone();
    let mut running =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(temp.join("state")));
    running.start_fallback().unwrap();
    let supervisor = Arc::new(Mutex::new(running));
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let checking = supervisor.clone();
    let responder = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(stream.try_clone().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert!(line.starts_with("GET /metrics "), "{line}");
        // The collector is blocked reading this answer, so it stands in the part of its poll
        // that runs outside the Supervisor lock, and the lock is free while the fetch is in
        // flight. Probing that with one instant `try_lock` races the test's own poll, which
        // takes the same lock every 5 ms to read `stats_json`: on a loaded gate the probe lands
        // inside such a read, the responder dies, the answer never goes out, and the collector
        // has nothing to collect. The proof is therefore a wait for a free moment, and the
        // answer is written after it, inside the 2 s the fetch allows.
        wait_until(
            "the supervisor lock to be free while the metrics fetch is in flight",
            PATIENCE,
            || checking.try_lock_recover().is_some(),
        );
        let body = "llamacpp:prompt_tokens_total 1000\nllamacpp:prompt_seconds_total 2\nllamacpp:tokens_predicted_total 240\nllamacpp:tokens_predicted_seconds_total 3\n";
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let shutdown = Arc::new(AtomicBool::new(false));
    let worker =
        spawn_performance_collector(supervisor.clone(), shutdown.clone(), Duration::from_secs(2));
    let row = wait_for("the background sampler to collect work", PATIENCE, || {
        let value: serde_json::Value =
            serde_json::from_str(&supervisor.lock_recover().stats_json()).unwrap();
        let row = value["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["model"] == model)
            .unwrap();
        (row["history"]["decode_tokens"] == 240).then(|| row.clone())
    });
    assert_eq!(row["history"]["decode_tps"], 80.0);
    assert_eq!(row["history"]["prompt_tps"], 500.0);
    assert_eq!(row["history"]["sessions"], 1);
    responder.join().unwrap();
    // The fixture listener is gone: a second fetch would fail. Ten views
    // must reuse the sampler's successful snapshot without double-counting.
    for _ in 0..10 {
        let (_, body) = telemetry_response(&supervisor);
        let value: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["stale"], false);
        assert_eq!(value["totals"]["decode_work_tokens"], 240);
    }
    shutdown.store(true, Ordering::SeqCst);
    worker.join().unwrap();
    supervisor.lock_recover().shutdown();
    let history = supervisor.lock_recover().performance.model_history();
    assert!(history.flush(true, crate::clock::unix_ms()).unwrap());
    assert!(temp.join("state/telemetry/model-speeds.json").is_file());
}

#[test]
fn telemetry_response_llama_success_fetches_weighted_metrics_outside_control_socket() {
    let temp = TempDir::new("daemon");
    // A pool port, kept: the launch of the model binds it before this test's listener does.
    let port = crate::test_ports::reserve_port();
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.default_port = Port::from(port);
    let mut running =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(temp.join("state")));
    running.start_fallback().unwrap();
    let supervisor = Arc::new(Mutex::new(running));
    let metrics_listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let responder_supervisor = Arc::clone(&supervisor);
    let responder = std::thread::spawn(move || {
        for stream in metrics_listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request_line = String::new();
            BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut request_line)
                .unwrap();
            let (body, done) = if request_line.starts_with("GET /metrics ") {
                assert!(
                    responder_supervisor.try_lock_recover().is_some(),
                    "loopback metrics I/O must run without the supervisor mutex"
                );
                (
                    "llamacpp:prompt_tokens_total 1200\n\
                         llamacpp:prompt_seconds_total 2\n\
                         llamacpp:tokens_predicted_total 240\n\
                         llamacpp:tokens_predicted_seconds_total 3\n",
                    true,
                )
            } else {
                ("OK", false)
            };
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
            if done {
                break;
            }
        }
    });

    let (status, json) = telemetry_response(&supervisor);
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();

    assert_eq!(status, 200);
    assert_eq!(value["available"], true);
    assert_eq!(value["stale"], false);
    assert_eq!(value["source"], "llama-cpp-metrics");
    assert_eq!(value["averages"]["prompt_tps"], 600.0);
    assert_eq!(value["averages"]["decode_tps"], 80.0);
    assert!(value["model"].as_str().is_some());
    assert!(value["pid"].as_u64().is_some());
    assert!(value["lifecycle_generation"].as_u64().is_some());
    assert!(value["uptime_ms"].as_u64().is_some());
    responder.join().unwrap();
    supervisor.lock_recover().shutdown();
}

#[test]
fn telemetry_response_ninfer_polls_supervisor_owned_request_log() {
    let temp = TempDir::new("daemon");
    let log_dir = temp.join("state");
    let request_log = log_dir.join("telemetry/ninfer-current.jsonl");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut model = config.models[0].clone();
    model.key = "ninfer-test".into();
    model.alias = "ninfer-fixture".into();
    model.backend = "ninfer".into();
    model.backend_kind = crate::backend_kind::BackendKind::NInfer;
    model.backend_runtime = "ninfer".into();
    model.mmproj = None;
    model.runtime_mode_profile = None;
    model.args = Vec::new();
    config.models.push(model);
    let fake_program = config.backends["llama-cpp"].program.clone();
    config.backends.get_mut("ninfer").unwrap().program = fake_program;
    let port = crate::test_ports::reserve_port();
    let mut running =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(log_dir));
    running
        .switch(
            LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    let records = [
        serde_json::json!({
            "artifact_type": "ninfer_serve_request_log",
            "schema_version": 20,
            "timestamp_unix_ms": 1,
            "server_instance_id": "server-a",
            "event": "server_start"
        }),
        serde_json::json!({
            "artifact_type": "ninfer_serve_request_log",
            "schema_version": 20,
            "timestamp_unix_ms": 2,
            "server_instance_id": "server-a",
            "event": "request_start",
            "request": { "request_id": 1 }
        }),
        serde_json::json!({
            "artifact_type": "ninfer_serve_request_log",
            "schema_version": 20,
            "timestamp_unix_ms": 3,
            "server_instance_id": "server-a",
            "event": "request_done",
            "request": { "request_id": 1 },
            "result": {
                "prompt_tokens": 12,
                "completion_tokens": 5,
                "computed_prefill_tokens": 10,
                "prefix_cache_hit_tokens": 2
            },
            "timings_seconds": { "prefill": 1.0, "decode": 1.0 },
            "speculative": { "drafted_tokens": 4, "accepted_tokens": 3 }
        }),
    ];
    let mut file = OpenOptions::new().append(true).open(&request_log).unwrap();
    for record in records {
        serde_json::to_writer(&mut file, &record).unwrap();
        file.write_all(b"\n").unwrap();
    }
    file.flush().unwrap();
    let supervisor = Arc::new(Mutex::new(running));

    let (status, json) = telemetry_response(&supervisor);
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();

    assert_eq!(status, 200);
    assert_eq!(value["available"], true);
    assert_eq!(value["stale"], false);
    assert_eq!(value["source"], "ninfer-request-log");
    assert_eq!(value["totals"]["generated_tokens"], 5);
    assert_eq!(value["averages"]["decode_tps"], 4.0);
    assert_eq!(value["model"], "ninfer-test");
    assert!(value["pid"].as_u64().is_some());
    assert!(value["lifecycle_generation"].as_u64().is_some());
    supervisor.lock_recover().shutdown();
}

#[test]
fn handle_connection_proxies_slots_from_current_model_port() {
    let body = r#"[{"id":0,"is_processing":true,"next_token":[{"n_decoded":42}]}]"#;
    let server = serve_once(vec![http_ok(body)]);
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    {
        // A running llama.cpp model: its backend, not a default, says where the slots are.
        let mut daemon = supervisor.lock_recover();
        daemon.set_current_port_for_test(Some(Port::from(server.port)));
        daemon.set_current_backend_for_test(Some(crate::backend_kind::BackendKind::LlamaCpp));
    }
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let (mut client, server_stream) = UnixStream::pair().unwrap();

    client
        .write_all(b"GET /slots HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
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

    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains(r#""n_decoded":42"#));
    assert!(
        requests
            .lock_recover()
            .json()
            .contains("\"path\":\"/slots\"")
    );
    assert_eq!(server.requests().len(), 1);
    assert!(server.requests()[0].starts_with(b"GET /slots HTTP/1.1\r\n"));
}

#[test]
fn handle_connection_serves_runtime_with_embedded_slots() {
    let temp = TempDir::new("daemon");
    // A pool port, kept: the launch of the model binds it before this test's listener does.
    let port = crate::test_ports::reserve_port();
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.default_port = Port::from(port);
    let mut running = Supervisor::with_terminal_output(config, None, false);
    running.start_fallback().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = String::new();
        BufReader::new(stream.try_clone().unwrap())
            .read_line(&mut request)
            .unwrap();
        assert_eq!(request.trim_end(), "GET /slots HTTP/1.1");
        let body = r#"[{"id":0,"is_processing":true,"params":{"temperature":0.6},"next_token":[{"n_decoded":42}]}]"#;
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
    });
    let supervisor = Arc::new(Mutex::new(running));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let (mut client, server_stream) = UnixStream::pair().unwrap();

    client
            .write_all(
                b"GET /runtime HTTP/1.1\r\nX-Inference-Brain-Client: tui-poll\r\nContent-Length: 0\r\n\r\n",
            )
            .unwrap();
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

    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.contains(r#""slots":[{"id":0"#));
    assert!(response.contains(r#""temperature":0.6"#));
    assert!(!requests.lock_recover().json().contains("/runtime"));
    server.join().unwrap();
    supervisor.lock_recover().shutdown();
}

#[test]
fn runtime_response_discards_slots_when_primary_changes_during_backend_io() {
    let temp = TempDir::new("daemon");
    // Both stay pool ports: the number of each is bound by the launch that carries it in its
    // command line, `first_port` by the start this test makes and `second_port` by the switch.
    let first_port = crate::test_ports::reserve_port();
    let second_port = crate::test_ports::reserve_port();
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.default_port = Port::from(first_port);
    let mut running = Supervisor::with_terminal_output(config, None, false);
    running.start_fallback().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", first_port)).unwrap();
    let supervisor = Arc::new(Mutex::new(running));
    let first_model = supervisor.lock_recover().current_model_key().unwrap();
    let (request_seen_tx, request_seen_rx) = mpsc::channel();
    let (release_response_tx, release_response_rx) = mpsc::channel();
    let backend = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = String::new();
        BufReader::new(stream.try_clone().unwrap())
            .read_line(&mut request)
            .unwrap();
        assert_eq!(request.trim_end(), "GET /slots HTTP/1.1");
        request_seen_tx.send(()).unwrap();
        release_response_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        let body = r#"[{"id":0,"is_processing":true,"next_token":[{"n_decoded":42}]}]"#;
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
    });
    let runtime_supervisor = Arc::clone(&supervisor);
    let runtime = std::thread::spawn(move || runtime_response(&runtime_supervisor));

    request_seen_rx
        .recv_timeout(Duration::from_secs(2))
        .unwrap();
    supervisor
        .lock_recover()
        .switch(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(second_port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    release_response_tx.send(()).unwrap();
    let (_, body) = runtime.join().unwrap();
    let value = serde_json::from_str::<serde_json::Value>(&body).unwrap();

    assert_ne!(value["primary"]["model"], first_model);
    assert_eq!(value["primary"]["model"], "dense-test");
    assert_eq!(value["slots"], serde_json::json!([]));
    assert_eq!(value["slots_error"], "primary changed while polling slots");
    backend.join().unwrap();
    supervisor.lock_recover().shutdown();
}

#[test]
fn handle_connection_returns_empty_slots_for_vllm_backend() {
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    supervisor
        .lock_recover()
        .set_current_backend_for_test(Some(crate::backend_kind::BackendKind::Vllm));
    supervisor
        .lock_recover()
        .set_current_port_for_test(Some(Port::from(18181)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let (mut client, server_stream) = UnixStream::pair().unwrap();

    client
        .write_all(b"GET /slots HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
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

    assert!(response.contains("HTTP/1.1 200 OK"));
    assert!(response.ends_with("[]"));
    assert!(
        requests
            .lock_recover()
            .json()
            .contains("\"path\":\"/slots\"")
    );
}

#[test]
fn ninfer_slots_and_runtime_are_empty_without_proxy_errors() {
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    {
        let mut supervisor = supervisor.lock_recover();
        supervisor.set_current_backend_for_test(Some(crate::backend_kind::BackendKind::NInfer));
        supervisor.set_current_port_for_test(Some(Port::from(9)));
    }

    assert_eq!(slots_response(&supervisor), (200, "[]".to_string()));
    assert_eq!(
        runtime_slots_snapshot(&supervisor),
        ("[]".to_string(), None)
    );
    let (_, runtime) = runtime_response(&supervisor);
    assert!(runtime.contains("\"slots\":[]"));
    assert!(runtime.contains("\"slots_error\":null"));
}
