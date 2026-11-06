//! The probe's calls to its backend: a cancelled probe stops waiting, and every request carries
//! the headers of every backend call.
use super::current_slots_json;
use super::runner::{PROBE_COMPLETION_PAYLOAD, post_probe_completion};
use crate::backend_kind::BackendKind;
use crate::units::Port;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A probe that is cancelled stops waiting on a backend that never answers.
#[test]
fn probe_fetch_honours_the_cancel_flag() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let silent_backend = std::thread::spawn(move || {
        let (_socket, _) = listener.accept().unwrap();
        // the connection stays open and silent until the probe has given up
        let _ = held.recv_timeout(Duration::from_secs(10));
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let canceller = {
        let cancel = Arc::clone(&cancel);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            cancel.store(true, Ordering::SeqCst);
        })
    };

    let started = Instant::now();
    let error =
        post_probe_completion(Port::from(port), Duration::from_secs(30), &cancel).unwrap_err();
    let waited = started.elapsed();
    canceller.join().unwrap();
    release.send(()).unwrap();
    silent_backend.join().unwrap();

    assert_eq!(error.to_string(), "request cancelled");
    assert!(waited < Duration::from_secs(5), "waited {waited:?}");
}

/// The probe's requests carry the headers every backend call carries. A `GET` used to
/// send neither `Content-Type` nor `Content-Length`; it sends the facade's pair now.
#[test]
fn probe_requests_carry_the_headers_of_every_backend_call() {
    let server = crate::testkit::serve_once(vec![
        crate::testkit::http_ok("[]"),
        crate::testkit::http_ok("{}"),
    ]);
    let port = server.port;
    let slots_path = BackendKind::LlamaCpp.capabilities().slots_path.unwrap();
    let cancel = Arc::new(AtomicBool::new(false));

    let slots = current_slots_json(
        Some(Port::from(port)),
        Some(BackendKind::LlamaCpp),
        Duration::from_secs(2),
    );
    post_probe_completion(Port::from(port), Duration::from_secs(2), &cancel).unwrap();

    assert_eq!(slots, "[]");
    assert_eq!(
        server.requests(),
        vec![
            format!(
                "GET {slots_path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .into_bytes(),
            format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PROBE_COMPLETION_PAYLOAD}",
                PROBE_COMPLETION_PAYLOAD.len()
            )
            .into_bytes(),
        ]
    );
}

#[test]
fn a_probe_answer_that_is_not_200_is_a_failed_fetch() {
    let server = crate::testkit::serve_once(vec![
        b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]"
            .to_vec(),
    ]);
    let cancel = Arc::new(AtomicBool::new(false));

    let error = post_probe_completion(Port::from(server.port), Duration::from_secs(2), &cancel)
        .unwrap_err();

    assert_eq!(error.to_string(), "HTTP/1.1 503 Service Unavailable");
}
