//! The pieces the function-limit refactor pulled out of the daemon: where probes write, how a
//! reply is entered in the request history, the history-save report and the accept loop's turn.
use super::{ControlState, post_to_context_probe};
use crate::config;
use crate::context_probe::ContextProbeManager;
use crate::daemon::connection::test_connection_context_using;
use crate::daemon::connections::disconnect_and_join_connection_tasks;
use crate::daemon::http::{HistoryEntry, write_http_response};
use crate::daemon::idle_turn::IdleTurn;
use crate::daemon::sampler::report_history_flush;
use crate::daemon::{ACCEPT_IDLE_WAIT, accept_one, probe_dir};
use crate::gpu::GpuCollector;
use crate::platform::ipc::{UnixListener, UnixStream};
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use crate::telemetry::RequestHistory;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

fn supervisor() -> Arc<Mutex<Supervisor>> {
    let config = config::parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap();
    Arc::new(Mutex::new(Supervisor::new(config, None)))
}

#[test]
fn run_daemon_stages_probes_write_below_the_log_dir_else_next_to_the_socket() {
    let socket = Path::new("/run/ib/control.sock");
    assert_eq!(
        probe_dir(Some(Path::new("/var/log/ib")), socket),
        PathBuf::from("/var/log/ib/context-probes")
    );
    assert_eq!(
        probe_dir(None, socket),
        PathBuf::from("/run/ib/context-probes")
    );
    // A socket with no parent at all still gets a directory.
    assert_eq!(
        probe_dir(None, Path::new("/")),
        PathBuf::from("/tmp/context-probes")
    );
}

#[test]
fn run_daemon_stages_a_reply_is_entered_in_the_history_unless_the_request_observes_it() {
    let history = Arc::new(Mutex::new(RequestHistory::new(8)));
    for (path, skip_request_history) in [("/switch", false), ("/telemetry/history", true)] {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let entry = HistoryEntry {
            method: "POST",
            path,
            started_at: Instant::now(),
            skip_request_history,
        };

        write_http_response(&mut server, (200, "{}".to_string()), &entry, &history).unwrap();
        drop(server);

        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"), "{reply}");
        assert!(reply.ends_with("\r\n\r\n{}"), "{reply}");
    }

    let recorded = history.lock_recover().json();
    assert!(recorded.contains(r#""path":"/switch""#), "{recorded}");
    assert!(!recorded.contains("/telemetry/history"), "{recorded}");
}

#[test]
fn run_daemon_stages_a_history_save_failure_is_reported_once_per_message() {
    let mut last = None;

    report_history_flush(Err::<(), _>("disk full"), &mut last);
    assert_eq!(last.as_deref(), Some("disk full"));
    report_history_flush(Err::<(), _>("disk full"), &mut last);
    assert_eq!(last.as_deref(), Some("disk full"));
    report_history_flush(Err::<(), _>("read-only"), &mut last);
    assert_eq!(last.as_deref(), Some("read-only"));
    report_history_flush(Ok::<_, &str>(()), &mut last);
    assert_eq!(last, None);
}

#[test]
fn run_daemon_stages_an_accept_turn_with_nobody_waiting_starts_no_task() {
    let temp = TempDir::new("daemon-accept");
    let listener = UnixListener::bind(temp.join("control.sock")).unwrap();
    listener.set_nonblocking(true).unwrap();
    let context = Arc::new(test_connection_context_using(
        supervisor(),
        Arc::new(Mutex::new(RequestHistory::new(8))),
        Arc::new(GpuCollector::new()),
        Arc::new(ContextProbeManager::new(temp.join("probes"))),
        None,
    ));
    let mut tasks = Vec::new();
    let mut idle = IdleTurn::new(ACCEPT_IDLE_WAIT);

    accept_one(&listener, &context, &mut tasks, &mut idle).unwrap();
    assert!(tasks.is_empty());

    let mut client = UnixStream::connect(temp.join("control.sock")).unwrap();
    client
        .write_all(b"GET /status HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();
    wait_until("the connection to be accepted", PATIENCE, || {
        accept_one(&listener, &context, &mut tasks, &mut idle).unwrap();
        !tasks.is_empty()
    });
    // The task keeps a handle on its connection until the daemon disconnects it, so the reply is
    // read as it arrives instead of up to the end of the stream.
    let mut reply = vec![0; 1 << 16];
    let read = client.read(&mut reply).unwrap();
    let reply = String::from_utf8_lossy(&reply[..read]);
    assert!(reply.starts_with("HTTP/1.1 200 OK"), "{reply}");
    disconnect_and_join_connection_tasks(&mut tasks);
}

#[test]
fn posting_to_a_control_state_serves_the_request_from_its_shared_state() {
    let temp = TempDir::new("daemon-probe-server");
    let state = ControlState {
        supervisor: supervisor(),
        requests: Arc::new(Mutex::new(RequestHistory::new(8))),
        gpu: Arc::new(GpuCollector::new()),
        context_probe: Arc::new(ContextProbeManager::new(temp.join("probes"))),
    };

    let reply = post_to_context_probe(state, "/context-probe/cancel", "{}");

    assert!(reply.starts_with("HTTP/1.1 200 OK"), "{reply}");
}
