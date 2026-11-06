//! `ControlClient` against a socket served by a stranger: it is not an answering daemon, and the
//! error says who serves it. This process claims another user id (`use_effective_uid`), so the
//! fake daemon, which really is this user, is a stranger to it.
use super::client::{ControlClient, READ_TIMEOUT};
use crate::platform::fs::{effective_uid, use_effective_uid};
use crate::platform::ipc::UnixListener;
use crate::testkit::TempDir;
use std::io::{Read, Write};
use std::thread;
use std::time::Duration;

const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";

/// A daemon that answers 200 to whatever it reads on each of `connections` connections, and
/// reports how many bytes it was sent in all.
fn answering_daemon(
    dir: &TempDir,
    connections: usize,
) -> (std::path::PathBuf, thread::JoinHandle<usize>) {
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let handle = thread::spawn(move || {
        let mut received = 0;
        for _ in 0..connections {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut input = Vec::new();
            let _ = stream.read_to_end(&mut input);
            // best effort: a client that gave up has nothing left to read
            let _ = stream.write_all(OK);
            received += input.len();
        }
        received
    });
    (socket, handle)
}

#[test]
fn a_socket_of_the_same_user_answers_and_a_socket_of_a_stranger_does_not() {
    let own = effective_uid();
    if own == 0 {
        crate::testkit::skip("root trusts every peer, so none is a stranger to it");
        return;
    }
    let dir = TempDir::new("client-peer");
    let (socket, server) = answering_daemon(&dir, 1);
    assert!(
        ControlClient::new(&socket).ping(),
        "a daemon of this user answers"
    );
    assert!(server.join().unwrap() > 0);

    let dir = TempDir::new("client-peer-stranger");
    let (socket, server) = answering_daemon(&dir, 2);
    let _stranger = use_effective_uid(own + 1);
    let client = ControlClient::new(&socket);

    assert!(
        !client.ping(),
        "a stranger's socket is not a running daemon"
    );
    let error = client.get_text("/gateway", READ_TIMEOUT).unwrap_err();
    assert!(
        error.to_string().contains(&format!("served by user {own}")),
        "{error}"
    );
    assert_eq!(
        server.join().unwrap(),
        0,
        "nothing was sent to the stranger"
    );
}
