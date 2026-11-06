//! A fake daemon on a Unix socket, for the tests of every control-socket client.
use crate::platform::ipc::{UnixListener, UnixStream};
use crate::testkit::TempDir;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::thread::{self, JoinHandle};

/// A complete `200 OK` with the body `{}`, the smallest reply a client accepts.
pub(crate) const OK_EMPTY: &[u8] =
    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";

/// Listens on a fresh socket in `dir` and hands the first connection to `handler` on its own
/// thread. The listener is bound before this returns, so a client may connect at once.
pub(crate) fn serve_with<T: Send + 'static>(
    dir: &TempDir,
    handler: impl FnOnce(UnixStream) -> T + Send + 'static,
) -> (PathBuf, JoinHandle<T>) {
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        handler(stream)
    });
    (socket, server)
}

/// Answers the first request with `response`; the handle yields the request bytes it saw.
/// Clients half-close a Unix connection once the request is written, so it ends at EOF.
pub(crate) fn serve_reply(dir: &TempDir, response: &[u8]) -> (PathBuf, JoinHandle<Vec<u8>>) {
    let response = response.to_vec();
    serve_with(dir, move |mut stream| {
        let mut request = Vec::new();
        stream.read_to_end(&mut request).unwrap();
        stream.write_all(&response).unwrap();
        request
    })
}
