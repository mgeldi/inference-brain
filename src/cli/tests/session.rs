use crate::cli::session::{join_daemon, request_daemon_shutdown, wait_for_daemon_ready};
use crate::daemon::connections::MAX_CONNECTION_TASKS;
use crate::daemon::options::DaemonOptions;
use crate::daemon::run_daemon;
use crate::daemon::tests::{
    daemon_test_config, process_is_alive, wait_for_log_occurrences, wait_for_processes_to_exit,
};
use crate::http_lite::{self, Limits, Request, Transport};
use crate::inference_gateway;
use crate::platform::ipc::UnixStream;
use crate::protocol::client::{ControlClient, MUTATION_TIMEOUT, READ_TIMEOUT};
use crate::testkit::backend::{config_with_fake_server, ready_script};
use crate::testkit::{PATIENCE, TempDir, wait_for_file_contains, wait_until};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const STATUS: Request<'static> = Request {
    method: "GET",
    path: "/status",
    headers: &[],
    body: b"",
};

#[test]
fn idle_daemon_starts_nothing_until_asked_and_unload_boots_no_fallback() {
    let temp = TempDir::new("daemon");
    let log = temp.join("fake.log");
    let script = format!(
        "#!/usr/bin/env bash\necho fake >> {}\necho 'main: starting the main loop...' >&2\nsleep 60\n",
        log.display()
    );
    let config = daemon_test_config(config_with_fake_server(&temp, &script));
    let socket = temp.join("control.sock");
    let shutdown = Arc::new(AtomicBool::new(false));
    let daemon_shutdown = Arc::clone(&shutdown);
    let daemon = std::thread::spawn({
        let socket = socket.clone();
        move || {
            run_daemon(
                config,
                DaemonOptions {
                    socket,
                    config_path: None,
                    last_model_file: None,
                    log_dir: None,
                    terminal_output: false,
                    idle: true,
                    release_stderr: false,
                },
                &daemon_shutdown,
            )
        }
    });
    wait_for_daemon_ready(&socket, PATIENCE).unwrap();

    let client = ControlClient::new(&socket);
    let status = client.get_text("/status", READ_TIMEOUT).unwrap();
    assert!(status.contains("\"state\":\"stopped\""), "{status}");
    assert!(!log.exists(), "an idle daemon launched a model");

    client.post_empty_text("/start", MUTATION_TIMEOUT).unwrap();
    wait_until("the started model to launch", PATIENCE, || log.exists());
    assert_eq!(fs::read_to_string(&log).unwrap().matches("fake").count(), 1);

    let unloaded = client.post_empty_text("/unload", MUTATION_TIMEOUT).unwrap();
    assert!(unloaded.contains("\"unloaded_model\""), "{unloaded}");
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        fs::read_to_string(&log).unwrap().matches("fake").count(),
        1,
        "unload must not boot a fallback"
    );

    request_daemon_shutdown(&socket).unwrap();
    shutdown.store(true, Ordering::SeqCst);
    join_daemon(daemon).unwrap();
}

#[test]
fn daemon_shutdown_disconnects_event_stream_clients() {
    let temp = TempDir::new("daemon");
    let config = daemon_test_config(config_with_fake_server(
        &temp,
        &ready_script(&temp.join("fake.log")),
    ));
    let socket = temp.join("control.sock");
    let shutdown = Arc::new(AtomicBool::new(false));
    let daemon_shutdown = Arc::clone(&shutdown);
    let daemon = std::thread::spawn({
        let socket = socket.clone();
        move || {
            run_daemon(
                config,
                DaemonOptions {
                    socket,
                    config_path: None,
                    last_model_file: None,
                    log_dir: None,
                    terminal_output: false,
                    idle: false,
                    release_stderr: false,
                },
                &daemon_shutdown,
            )
        }
    });
    wait_for_daemon_ready(&socket, PATIENCE).unwrap();

    let mut stream = UnixStream::connect(&socket).unwrap();
    stream
        .write_all(b"GET /events/stream HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" {
            break;
        }
    }
    let mut snapshot = String::new();
    reader.read_line(&mut snapshot).unwrap();
    assert!(snapshot.contains("\"type\":\"snapshot\""));

    request_daemon_shutdown(&socket).unwrap();
    shutdown.store(true, Ordering::SeqCst);
    join_daemon(daemon).unwrap();

    // Once the daemon disconnects subscribers, the stream must reach EOF
    // instead of blocking forever on the next event.
    let mut rest = String::new();
    reader.read_to_string(&mut rest).unwrap();
}

#[test]
fn connection_cap_answers_with_a_parseable_503_and_still_counts_as_responding() {
    let temp = TempDir::new("daemon");
    let config = daemon_test_config(config_with_fake_server(
        &temp,
        &ready_script(&temp.join("fake.log")),
    ));
    let socket = temp.join("control.sock");
    let shutdown = Arc::new(AtomicBool::new(false));
    let daemon_shutdown = Arc::clone(&shutdown);
    let daemon = std::thread::spawn({
        let socket = socket.clone();
        move || {
            run_daemon(
                config,
                DaemonOptions {
                    socket,
                    config_path: None,
                    last_model_file: None,
                    log_dir: None,
                    terminal_output: false,
                    idle: false,
                    release_stderr: false,
                },
                &daemon_shutdown,
            )
        }
    });
    wait_for_daemon_ready(&socket, PATIENCE).unwrap();

    // Event-stream subscribers hold a connection slot each. Reading every
    // response header proves the daemon has admitted that subscriber before
    // the next one connects, so exactly MAX_CONNECTION_TASKS are live.
    let mut subscribers = Vec::new();
    for _ in 0..MAX_CONNECTION_TASKS {
        let mut stream = UnixStream::connect(&socket).unwrap();
        stream
            .write_all(b"GET /events/stream HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.starts_with("HTTP/1.1 200 "), "{line}");
        subscribers.push(reader);
    }

    let limits = Limits {
        timeout: Duration::from_secs(2),
        max_response_bytes: 64 * 1024,
        cancel: None,
    };
    let response = http_lite::send(&Transport::Unix(socket.clone()), &STATUS, &limits)
        .expect("the rejected connection still receives a well-formed reply");
    assert_eq!(response.status, 503, "{response:?}");
    assert_eq!(response.header("Connection"), Some("close"), "{response:?}");
    assert_eq!(
        response.text().unwrap(),
        r#"{"error":"too many connections"}"#
    );
    // A one-shot TUI must attach to this daemon rather than start another.
    assert!(ControlClient::new(&socket).ping());

    drop(subscribers);
    shutdown.store(true, Ordering::SeqCst);
    join_daemon(daemon).unwrap();
}

#[test]
fn daemon_shutdown_drops_supervisor_children_before_returning() {
    let temp = TempDir::new("daemon");
    let log = temp.join("fake.log");
    // The backend serves until it is told to stop, as the other fake backends of the daemon
    // tests do. It must not end on its own: the daemon's stop samples the host's GPU (it runs
    // `nvidia-smi`) and its performance session before it signals the child, and with several
    // test processes probing the same host that takes seconds. A child that lived for a fixed
    // 2 s was already gone when the daemon looked for it (a stop reaps an exited child and
    // signals nothing), so `term` never came. What this test pins is that the daemon's shutdown
    // signals a live child before it returns, however long it takes to get there.
    let script = format!(
        "#!/usr/bin/env bash\ntrap 'echo term >> {}; exit 0' TERM\necho started >> {}\necho 'main: starting the main loop...' >&2\necho 'srv  update_slots: all slots are idle' >&2\nwhile true; do sleep 0.05; done\n",
        log.display(),
        log.display()
    );
    let config = daemon_test_config(config_with_fake_server(&temp, &script));
    let socket = temp.join("control.sock");
    let shutdown = Arc::new(AtomicBool::new(false));
    let daemon_shutdown = Arc::clone(&shutdown);
    let daemon = std::thread::spawn({
        let socket = socket.clone();
        move || {
            run_daemon(
                config,
                DaemonOptions {
                    socket,
                    config_path: None,
                    last_model_file: None,
                    log_dir: None,
                    terminal_output: false,
                    idle: false,
                    release_stderr: false,
                },
                &daemon_shutdown,
            )
        }
    });

    wait_for_daemon_ready(&socket, PATIENCE).unwrap();
    request_daemon_shutdown(&socket).unwrap();
    shutdown.store(true, Ordering::SeqCst);
    join_daemon(daemon).unwrap();

    wait_for_file_contains(&log, "term");
}

#[test]
fn daemon_shutdown_cancels_probe_while_a_connection_holds_shared_state() {
    let temp = TempDir::new("daemon");
    let log = temp.join("fake.log");
    let script = format!(
        "#!/usr/bin/env bash\ntrap 'exit 0' TERM\necho started $$ \"$@\" >> {}\necho 'main: starting the main loop...' >&2\necho 'srv  update_slots: all slots are idle' >&2\nwhile true; do sleep 0.05; done\n",
        log.display()
    );
    let config = daemon_test_config(config_with_fake_server(&temp, &script));
    let primary_port_needle = format!(
        "--port {}",
        inference_gateway::private_port(config.settings.default_port).unwrap()
    );
    let socket = temp.join("control.sock");
    let shutdown = Arc::new(AtomicBool::new(false));
    let daemon_shutdown = Arc::clone(&shutdown);
    let daemon = std::thread::spawn({
        let socket = socket.clone();
        move || {
            run_daemon(
                config,
                DaemonOptions {
                    socket,
                    config_path: None,
                    last_model_file: None,
                    log_dir: None,
                    terminal_output: false,
                    idle: false,
                    release_stderr: false,
                },
                &daemon_shutdown,
            )
        }
    });
    wait_for_daemon_ready(&socket, PATIENCE).unwrap();
    // Only the primary starts on the ephemeral port; there is no approval sidecar.
    wait_for_log_occurrences(&log, &primary_port_needle, 1);

    let mut idle_connection = UnixStream::connect(&socket).unwrap();
    idle_connection
        .write_all(b"GET /status HTTP/1.1\r\n")
        .unwrap();
    let body = serde_json::json!({
        "model": "inference-brain",
        "preset": "balanced",
        "profile": "quick",
    });
    ControlClient::new(&socket)
        .post_text("/context-probe/start", &body, MUTATION_TIMEOUT)
        .unwrap();
    wait_for_log_occurrences(&log, "--port 18080", 1);
    let port_zero_starts_before_shutdown = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .filter(|line| line.contains(&primary_port_needle))
        .count();
    let probe_pid = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .find(|line| line.contains("--port 18080"))
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|pid| pid.parse::<u32>().ok())
        .unwrap();

    request_daemon_shutdown(&socket).unwrap();
    shutdown.store(true, Ordering::SeqCst);
    join_daemon(daemon).unwrap();

    assert!(!process_is_alive(probe_pid));
    assert_eq!(
        fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter(|line| line.contains(&primary_port_needle))
            .count(),
        port_zero_starts_before_shutdown,
        "daemon shutdown must release the probe lease without restoring the primary"
    );
    let child_pids = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .filter_map(|pid| pid.parse::<u32>().ok())
        .collect::<Vec<_>>();
    wait_for_processes_to_exit(&child_pids);
    idle_connection
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut rest = String::new();
    assert_eq!(idle_connection.read_to_string(&mut rest).unwrap(), 0);
}
