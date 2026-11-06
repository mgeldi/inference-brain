//! A loopback HTTP server that plays back canned responses, for tests of HTTP clients.
//!
//! This file depends on `std` only, so integration tests may include it with
//! `#[path = "../src/testkit/http.rs"]`.

use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

/// A client that connects and then says nothing must not keep the server thread forever.
const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// A complete `200 OK` response carrying `body`; the connection closes after it.
pub(crate) fn http_ok(body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// Serves `responses` on a loopback port, one per request in the order given. Each request
/// gets its own connection, which the server closes after the response; the request line,
/// headers and a `Content-Length` body are read in full, a chunked body is not. Once every
/// response is used the listener goes away. Dropping the server stops it early.
///
/// The port is bound before this returns, so a client can connect right away.
pub(crate) fn serve_once(responses: Vec<Vec<u8>>) -> LocalServer {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind a loopback port");
    let port = listener.local_addr().expect("the bound address").port();
    // The server thread sends each request here, so the log needs no lock (this file is std-only
    // and cannot name `crate::sync`).
    let (sender, received) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let thread = std::thread::spawn({
        let stop = Arc::clone(&stop);
        move || serve(&listener, responses, &sender, &stop)
    });
    LocalServer {
        port,
        received,
        seen: RefCell::new(Vec::new()),
        stop,
        thread: Some(thread),
    }
}

pub(crate) struct LocalServer {
    pub port: u16,
    received: Receiver<Vec<u8>>,
    seen: RefCell<Vec<Vec<u8>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl LocalServer {
    /// The raw bytes of every request received so far. A request is recorded before its
    /// response is written, so once a client has the response its request is listed here;
    /// for a request nobody waits on, poll with `wait_until`.
    pub(crate) fn requests(&self) -> Vec<Vec<u8>> {
        let mut seen = self.seen.borrow_mut();
        seen.extend(self.received.try_iter());
        seen.clone()
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // best effort: a connection wakes a blocked accept; it is refused once every
        // response was served and the listener is gone
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(thread) = self.thread.take() {
            // best effort: a server thread that panicked already failed the test that used it
            let _ = thread.join();
        }
    }
}

fn serve(
    listener: &TcpListener,
    responses: Vec<Vec<u8>>,
    requests: &Sender<Vec<u8>>,
    stop: &AtomicBool,
) {
    let mut responses = responses.into_iter();
    let mut next = responses.next();
    while let Some(response) = &next {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        if stop.load(Ordering::SeqCst) {
            return;
        }
        // best effort: a client that hangs up mid-request is skipped, not answered
        let Ok(request) = read_request(&mut stream) else {
            continue;
        };
        if request.is_empty() {
            continue;
        }
        // best effort: the receiver is gone only when the `LocalServer` was dropped
        let _ = requests.send(request);
        // best effort: a client that stopped reading has nothing left to fail
        let _ = stream.write_all(response).and_then(|()| stream.flush());
        next = responses.next();
    }
}

/// The bytes of one request: the head up to the blank line plus `Content-Length` body bytes.
/// Empty when the peer closed without sending anything.
fn read_request(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    let mut request = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_len = loop {
        if let Some(end) = find(&request, b"\r\n\r\n") {
            break end + 4;
        }
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Ok(request);
        }
        request.extend_from_slice(&chunk[..read]);
    };
    let total = head_len + content_length(&request[..head_len]);
    while request.len() < total {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        request.extend_from_slice(&chunk[..read]);
    }
    Ok(request)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn content_length(head: &[u8]) -> usize {
    String::from_utf8_lossy(head)
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse().ok())
        .unwrap_or(0)
}
