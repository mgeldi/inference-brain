//! The accept loop itself: an `accept` that fails and does not end the listener, the report of
//! each kind of failure and the interval it repeats after, the backoff between retries, a
//! listener task that ended and is respawned, a rebind that retries, restores or gives up, and
//! the reaping of finished connection tasks. The gateway these run over, and the fixture every
//! gateway test starts from, is `core_tests`.

use super::core_tests::{
    FIXTURE_TOKEN, claimed_token_gateway_fixture, gateway_fixture, make_sleeping,
};
use super::*;
use crate::testkit::{PATIENCE, wait_until};
use std::collections::VecDeque;
use std::io::{Read, Write};

/// Replays `failures`, then accepts from a real listener.
struct Scripted {
    failures: VecDeque<io::Error>,
    listener: tokio::net::TcpListener,
}
impl Accept for Scripted {
    async fn accept(&mut self) -> io::Result<(TcpStream, SocketAddr)> {
        if let Some(failure) = self.failures.pop_front() {
            return Err(failure);
        }
        self.listener.accept().await
    }
}

fn os_error(code: i32) -> io::Error {
    io::Error::from_raw_os_error(code)
}
/// Runs an accept loop that first fails with `failures`; returns its port and task.
fn scripted_loop(
    gateway: &GatewayPorts,
    public: Port,
    failures: Vec<io::Error>,
) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let _entered = gateway.runtime.enter();
    let scripted = Scripted {
        failures: failures.into(),
        listener: tokio::net::TcpListener::from_std(listener).unwrap(),
    };
    let env = gateway.accept_env(public, private_port(public).unwrap(), "127.0.0.1");
    (port, gateway.runtime.spawn(accept_loop(scripted, env)))
}
fn get_health(port: Port) -> String {
    let mut client = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port.get())).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    client
        .write_all(
            format!("GET /health HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {FIXTURE_TOKEN}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    response
}
pub(super) fn recorded(gateway: &GatewayPorts, kind: &str) -> Vec<String> {
    let log: serde_json::Value =
        serde_json::from_str(&gateway.events.lock_recover().json()).unwrap();
    log["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == kind)
        .map(|event| event["message"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn accept_errors_do_not_end_the_listener() {
    let (_owner, gateway, state, clock, public, _) = gateway_fixture();
    make_sleeping(&state, &clock);
    let (port, task) = scripted_loop(
        &gateway,
        public,
        vec![os_error(libc::EMFILE), os_error(libc::EMFILE)],
    );
    assert!(get_health(Port::from(port)).starts_with("HTTP/1.1 200"));
    assert!(!task.is_finished());
}

#[test]
fn accept_error_is_reported_once_per_kind() {
    let (_owner, gateway, state, clock, public, _) = gateway_fixture();
    make_sleeping(&state, &clock);
    let (port, _task) = scripted_loop(
        &gateway,
        public,
        vec![
            os_error(libc::EMFILE),
            os_error(libc::EMFILE),
            os_error(libc::ECONNABORTED),
            os_error(libc::ECONNABORTED),
            os_error(libc::ENFILE),
        ],
    );
    assert!(get_health(Port::from(port)).starts_with("HTTP/1.1 200"));
    let reports = recorded(&gateway, "gateway_accept_error");
    let count = |code: i32| {
        let text = format!("os error {code}");
        reports.iter().filter(|line| line.contains(&text)).count()
    };
    assert_eq!(reports.len(), 3, "{reports:?}");
    assert_eq!(count(libc::EMFILE), 1, "{reports:?}");
    assert_eq!(count(libc::ECONNABORTED), 1, "{reports:?}");
    assert_eq!(count(libc::ENFILE), 1, "{reports:?}");
}

#[test]
fn accept_error_report_repeats_after_the_interval() {
    let start = Instant::now();
    let mut throttle = ReportThrottle::new(Duration::from_secs(60));
    let emfile = FailureKind::Os(libc::EMFILE);
    let enfile = FailureKind::Os(libc::ENFILE);
    assert!(throttle.admit(emfile, start));
    assert!(!throttle.admit(emfile, start + Duration::from_secs(59)));
    assert!(throttle.admit(enfile, start + Duration::from_secs(59)));
    assert!(throttle.admit(emfile, start + Duration::from_secs(60)));
    assert!(!throttle.admit(emfile, start + Duration::from_secs(61)));
}

#[test]
fn accept_backoff_doubles_to_one_second_and_aborted_connections_retry_at_once() {
    let mut backoff = Backoff::new();
    let aborted = os_error(libc::ECONNABORTED);
    let interrupted = io::Error::from(io::ErrorKind::Interrupted);
    let exhausted = os_error(libc::EMFILE);
    let delays = [50, 100, 200, 400, 800, 1000, 1000];
    for delay in delays {
        assert_eq!(backoff.after(&aborted), None);
        assert_eq!(backoff.after(&interrupted), None);
        assert_eq!(
            backoff.after(&exhausted),
            Some(Duration::from_millis(delay))
        );
    }
    backoff.reset();
    let other = io::Error::from(io::ErrorKind::PermissionDenied);
    assert_eq!(backoff.after(&other), Some(Duration::from_millis(50)));
}

#[test]
fn finished_listener_task_is_respawned_by_ensure_host() {
    let (_owner, gateway, state, clock, public, _) = gateway_fixture();
    make_sleeping(&state, &clock);
    // An aborted accept task is finished the same way a panicked one is.
    gateway.listeners.lock_recover()[&public].task.abort();
    wait_until("the listener task to end", PATIENCE, || {
        gateway.listeners.lock_recover()[&public].task.is_finished()
    });

    gateway.ensure_host(public, "127.0.0.1").unwrap();

    assert!(!gateway.listeners.lock_recover()[&public].task.is_finished());
    assert!(get_health(public).starts_with("HTTP/1.1 200"));
    assert_eq!(recorded(&gateway, "gateway_listener_respawned").len(), 1);
}

#[test]
fn failed_rebind_restores_the_previous_listener() {
    // A port that may reach beyond the loopback is published only with a token (D-003).
    let (_owner, gateway, state, clock, public, _) = claimed_token_gateway_fixture();
    make_sleeping(&state, &clock);
    // TEST-NET-2 is never assigned to this host, so the bind fails with a non-retried error.
    let error = gateway.ensure_host(public, "198.51.100.1").unwrap_err();
    assert!(
        matches!(&error, ListenError::Bind { host, .. } if host == "198.51.100.1"),
        "{error:?}"
    );
    assert!(
        error
            .to_string()
            .starts_with("bind public inference 198.51.100.1:"),
        "{error}"
    );
    assert_eq!(gateway.listeners.lock_recover()[&public].host, "127.0.0.1");
    assert!(get_health(public).starts_with("HTTP/1.1 200"));
}

#[test]
fn rebind_retries_address_in_use_until_it_frees() {
    let holder = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = holder.local_addr().unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        drop(holder);
    });
    // The attempt count is a ceiling: the loop stops at the first success.
    let bound = bind_with_retry(&[address], 100, Duration::from_millis(50));
    release.join().unwrap();
    assert_eq!(bound.unwrap().local_addr().unwrap(), address);
}

#[test]
fn rebind_gives_up_with_address_in_use_after_the_last_attempt() {
    let holder = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = holder.local_addr().unwrap();
    let started = Instant::now();
    let error = bind_with_retry(&[address], 3, Duration::from_millis(20)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
    // Three attempts wait twice; the lower bound is what proves a retry happened.
    assert!(started.elapsed() >= Duration::from_millis(40));
}

#[test]
fn rebind_does_not_retry_other_errors() {
    let unassigned = SocketAddr::from(([198, 51, 100, 1], 0));
    let started = Instant::now();
    let error = bind_with_retry(&[unassigned], 5, Duration::from_secs(1)).unwrap_err();
    assert_ne!(error.kind(), io::ErrorKind::AddrInUse);
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn connection_tasks_are_reaped_when_finished() {
    let (_owner, gateway, state, clock, public, _) = gateway_fixture();
    make_sleeping(&state, &clock);
    for _ in 0..5 {
        assert!(get_health(public).starts_with("HTTP/1.1 200"));
    }
    let held = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, public.get())).unwrap();
    wait_until("the held connection to be tracked", PATIENCE, || {
        gateway.connection_count() >= 1
    });
    wait_until("finished connection tasks to be reaped", PATIENCE, || {
        // Every accept reaps; the throwaway connection is the nudge.
        drop(std::net::TcpStream::connect((
            Ipv4Addr::LOCALHOST,
            public.get(),
        )));
        gateway.connection_count() <= 3
    });
    drop(held);
}
