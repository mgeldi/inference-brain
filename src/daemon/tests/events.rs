//! The event stream: snapshots, future events, and releasing closed or half-closed clients.
use super::stop_backends;
use crate::daemon::connection::{handle_connection, handle_event_stream, test_connection_context};
use crate::platform::ipc::UnixStream;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use crate::telemetry::RequestHistory;
use crate::testkit::TempDir;
use crate::testkit::backend::{config_with_fake_server, ready_script};
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

#[test]
fn idle_event_stream_releases_a_closed_client_but_keeps_a_half_closed_reader() {
    let temp = TempDir::new("daemon");
    let supervisor = Arc::new(Mutex::new(Supervisor::new(
        config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
        None,
    )));
    let context = test_connection_context(
        Arc::clone(&supervisor),
        Arc::new(Mutex::new(RequestHistory::new(8))),
    );
    let (mut client, server) = UnixStream::pair().unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    client.shutdown(Shutdown::Write).unwrap();
    let (done_tx, done_rx) = mpsc::channel();
    let worker = thread::spawn(move || {
        let result = handle_event_stream(server, &context);
        done_tx.send(()).unwrap();
        result
    });
    let mut reader = BufReader::new(&mut client);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" {
            break;
        }
    }
    let mut snapshot = String::new();
    reader.read_line(&mut snapshot).unwrap();
    assert!(snapshot.contains("snapshot"));
    assert!(
        done_rx.recv_timeout(Duration::from_millis(150)).is_err(),
        "half-closing the request must leave the event reader connected"
    );
    drop(reader);
    drop(client);
    let exited = done_rx.recv_timeout(Duration::from_secs(1)).is_ok();
    supervisor.lock_recover().disconnect_event_subscribers();
    worker.join().unwrap().unwrap();
    assert!(
        exited,
        "an idle disconnected event stream retained its server task"
    );
}

#[test]
fn event_stream_subscribing_after_shutdown_does_not_hold_the_daemon_open() {
    let temp = TempDir::new("daemon");
    let supervisor = Arc::new(Mutex::new(Supervisor::new(
        config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
        None,
    )));
    let context = test_connection_context(
        Arc::clone(&supervisor),
        Arc::new(Mutex::new(RequestHistory::new(8))),
    );
    context.control.request_shutdown();
    supervisor.lock_recover().disconnect_event_subscribers();
    let (_client, server) = UnixStream::pair().unwrap();
    let (done_tx, done_rx) = mpsc::channel();
    let worker = thread::spawn(move || {
        let result = handle_event_stream(server, &context);
        done_tx.send(()).unwrap();
        result
    });
    let exited = done_rx.recv_timeout(Duration::from_secs(1)).is_ok();
    supervisor.lock_recover().disconnect_event_subscribers();
    worker.join().unwrap().unwrap();
    assert!(exited, "a late subscription survived the shutdown flag");
}

#[test]
fn handle_connection_streams_snapshot_and_future_events() {
    let temp = TempDir::new("daemon");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let (mut client, server) = UnixStream::pair().unwrap();

    client
        .write_all(b"GET /events/stream HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    let server_supervisor = Arc::clone(&supervisor);
    let server_requests = Arc::clone(&requests);
    let handle = std::thread::spawn(move || {
        handle_connection(server, server_supervisor, server_requests, None).unwrap();
    });
    let mut reader = BufReader::new(client);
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
    assert!(snapshot.contains("\"state\":\"stopped\""));

    supervisor.lock_recover().start_fallback().unwrap();

    let mut event = String::new();
    reader.read_line(&mut event).unwrap();
    assert!(event.contains("\"type\":\"event\""));
    assert!(event.contains("\"kind\":\"model_started\""));
    assert!(event.contains(&format!("\"model\":\"{}\"", "vision-test")));

    drop(reader);
    supervisor.lock_recover().restart().unwrap();
    handle.join().unwrap();

    let json = requests.lock_recover().json();
    assert!(json.contains("\"path\":\"/events/stream\""));
    assert!(json.contains("\"status\":200"));
    // The restart above just spawned a backend whose first act is to write `fake.log` here.
    stop_backends(&mut supervisor.lock_recover());
}
