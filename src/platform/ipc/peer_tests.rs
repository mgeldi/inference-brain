//! Who is at the other end of a control socket: the decision on a peer's user id as a pure
//! function (no second account is available to a test), and the connect that applies it to a
//! real socket, with this process claiming another user id so that the server, which really is
//! this user, is a stranger to it.
use super::peer::peer_trusted;
use super::*;
use crate::platform::fs::{effective_uid, use_effective_uid};
use crate::testkit::{PATIENCE, TempDir};
use std::io::Read;
use std::time::Duration;

#[test]
fn the_decision_trusts_this_user_and_root_and_nobody_else() {
    assert!(peer_trusted(1000, 1000), "this user");
    assert!(peer_trusted(0, 1000), "root");
    assert!(!peer_trusted(1001, 1000), "another user");
    assert!(!peer_trusted(65534, 1000), "nobody");
    // The user id of the process is what counts, not 1000 in particular.
    assert!(peer_trusted(1001, 1001));
    assert!(!peer_trusted(1000, 1001));
    // Root trusts itself, and a stranger is still a stranger to root.
    assert!(peer_trusted(0, 0));
    assert!(!peer_trusted(1000, 0));
}

/// A listening socket in a fresh directory.
fn serve(name: &str) -> (TempDir, std::path::PathBuf, UnixListener) {
    let temp = TempDir::new(name);
    let path = temp.join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    (temp, path, listener)
}

fn deadline() -> Instant {
    Instant::now() + PATIENCE
}

#[test]
fn a_socket_served_by_the_same_user_connects() {
    let (_temp, path, listener) = serve("ipc-peer-same");

    let stream = connect_before(&path, deadline()).unwrap();

    let (_accepted, _) = listener.accept().unwrap();
    drop(stream);
}

#[test]
fn a_socket_served_by_another_user_is_refused_with_its_uid_and_path() {
    let own = effective_uid();
    if own == 0 {
        crate::testkit::skip("root trusts every peer, so none is a stranger to it");
        return;
    }
    let (_temp, path, _listener) = serve("ipc-peer-stranger");
    let _stranger = use_effective_uid(own + 1);

    let error = connect_before(&path, deadline()).unwrap_err();

    assert!(
        matches!(&error, IpcError::PeerNotOwner { path: named, uid } if *named == path && *uid == own),
        "{error}"
    );
    let text = error.to_string();
    assert!(text.contains(&path.display().to_string()), "{text}");
    assert!(text.contains(&own.to_string()), "{text}");
    assert!(text.contains("INFERENCE_BRAIN_SOCKET"), "{text}");
}

#[test]
fn a_refused_peer_is_sent_nothing_and_a_request_to_it_fails_before_it_is_written() {
    let own = effective_uid();
    if own == 0 {
        crate::testkit::skip("root trusts every peer, so none is a stranger to it");
        return;
    }
    let (_temp, path, listener) = serve("ipc-peer-nothing-sent");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut received = Vec::new();
        stream.read_to_end(&mut received).unwrap();
        received
    });
    let _stranger = use_effective_uid(own + 1);
    let request = crate::http_lite::Request {
        method: "GET",
        path: "/gateway",
        headers: &[("Authorization", "Bearer secret")],
        body: b"",
    };
    let limits = crate::http_lite::Limits {
        timeout: Duration::from_secs(5),
        max_response_bytes: 64 * 1024,
        cancel: None,
    };

    let error = crate::http_lite::send(&crate::http_lite::Transport::Unix(path), &request, &limits)
        .unwrap_err();

    assert!(error.to_string().contains("served by user"), "{error}");
    assert_eq!(
        server.join().unwrap(),
        b"",
        "not a byte reached the stranger"
    );
}
