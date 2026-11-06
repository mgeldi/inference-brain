//! A loopback HTTP server that serves one file the way a download server does, and misbehaves the
//! way a bad link does: it honours `Range` and `If-Range`, names the version of its file with an
//! `ETag` or a `Last-Modified`, cuts a body short, goes silent, dribbles, and waits for the test
//! before it sends the rest. The file can be replaced between two requests
//! ([`Behavior::CutThenReplace`]). Test builds only.
//!
//! The server chooses its answer from the request, so it is hand-written, as the `testkit` header
//! says such a server must be. Each connection gets the next [`Behavior`] of the list, and the last
//! one repeats. Every answer says `Connection: close`: the server drops each connection after one
//! answer, and a client that pooled it would send its next request into a closed socket. Every
//! connection runs on a thread of its own, and the server joins them all when it drops; a
//! connection a test leaves open ends when the client hangs up or after [`PATIENCE`].

use super::Part;
use crate::sync::LockExt;
use crate::testkit::{PATIENCE, wait_until};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// How one connection is answered.
#[derive(Clone, Debug)]
pub(in crate::product) enum Behavior {
    /// Honours `Range`. The body of this answer ends after `cut` bytes when it is `Some`, with the
    /// length still promised in the head: a connection that dropped.
    Serve { cut: Option<usize> },
    /// Ignores `Range`: always the whole file as a `200`.
    Whole,
    /// Answers a `Range` with `416`, and a plain request with the whole file.
    RefusesRange,
    /// Honours `Range` but not `If-Range`: a range of the file as it is now, whatever version the
    /// client asked for. A server that does this splices two versions unless the client checks.
    IgnoresIfRange,
    /// Honours `Range`; the body of this answer ends after `cut` bytes, and **before** the
    /// connection closes the file served is replaced by `with`: a file that changed under a
    /// download that dropped.
    CutThenReplace { cut: usize, with: Vec<u8> },
    /// Honours `Range`, and sends `chunk` bytes of the answer every `gap`: slow, and alive.
    Dribble { chunk: usize, gap: Duration },
    /// Honours `Range`, sends the head and `first` bytes of the answer, and then nothing until
    /// the client hangs up.
    Silent { first: usize },
    /// Honours `Range`, sends the head and `first` bytes, and sends the rest when the test calls
    /// [`RangeServer::release`].
    Gated { first: usize },
    /// A `200` with no `Content-Length` whose body ends where the connection does.
    Unannounced,
    /// These bytes, then the connection closes.
    Raw(Vec<u8>),
}

/// How the server names a version of its file.
#[derive(Clone, Copy, Debug)]
pub(in crate::product) enum Validators {
    /// A strong `ETag`.
    ETag,
    /// A `Last-Modified` date only.
    LastModified,
    /// A weak `ETag` (`W/"..."`) only: it vouches for nothing a resume can use.
    WeakETag,
    /// No validator at all.
    Neither,
}

/// The server: a listener, a thread that accepts, and the requests it saw.
pub(in crate::product) struct RangeServer {
    pub(in crate::product) port: u16,
    shared: Arc<Shared>,
    /// Dropped before the threads are joined, so that a gated connection stops waiting.
    release: Option<Sender<()>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// What the connection threads share.
struct Shared {
    body: Mutex<Vec<u8>>,
    validators: Validators,
    behaviors: Vec<Behavior>,
    seen: Mutex<Vec<String>>,
    release: Mutex<Option<Receiver<()>>>,
}

impl RangeServer {
    /// Serves `body` with a strong `ETag`, answering the connections in the order of `behaviors`
    /// (the last repeats).
    pub(in crate::product) fn start(body: &[u8], behaviors: Vec<Behavior>) -> Self {
        Self::start_with(body, Validators::ETag, behaviors)
    }

    /// [`RangeServer::start`], naming the versions of the file the way `validators` says.
    pub(in crate::product) fn start_with(
        body: &[u8],
        validators: Validators,
        behaviors: Vec<Behavior>,
    ) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind a loopback port");
        let port = listener.local_addr().expect("the bound address").port();
        let (release, released) = mpsc::channel();
        let shared = Arc::new(Shared {
            body: Mutex::new(body.to_vec()),
            validators,
            behaviors,
            seen: Mutex::new(Vec::new()),
            release: Mutex::new(Some(released)),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let (shared, stop) = (Arc::clone(&shared), Arc::clone(&stop));
            move || accept_all(&listener, &shared, &stop)
        });
        Self {
            port,
            shared,
            release: Some(release),
            stop,
            thread: Some(thread),
        }
    }

    /// The address a client asks.
    pub(in crate::product) fn url(&self) -> String {
        format!("http://127.0.0.1:{}/runtime.tar.gz", self.port)
    }

    /// The version the server names the file it serves now with: the value a client sends back as
    /// `If-Range`. `None` when the server names none, or only a weak one.
    pub(in crate::product) fn validator(&self) -> Option<String> {
        let body = self.shared.body.lock_recover();
        version_of(self.shared.validators, &body).1
    }

    /// The heads of the requests seen so far, in the order they were read.
    pub(in crate::product) fn requests(&self) -> Vec<String> {
        self.shared.seen.lock_recover().clone()
    }

    /// The value of the `Range` header of each request seen, `None` for a request without one.
    pub(in crate::product) fn ranges(&self) -> Vec<Option<String>> {
        self.requests()
            .iter()
            .map(|head| header(head, "range"))
            .collect()
    }

    /// The value of the `If-Range` header of each request seen, `None` for a request without one.
    pub(in crate::product) fn if_ranges(&self) -> Vec<Option<String>> {
        self.requests()
            .iter()
            .map(|head| header(head, "if-range"))
            .collect()
    }

    /// Lets a [`Behavior::Gated`] connection send the rest of its answer.
    pub(in crate::product) fn release(&self) {
        if let Some(gate) = &self.release {
            // best effort: the connection may have ended already
            let _ = gate.send(());
        }
    }
}

impl Drop for RangeServer {
    fn drop(&mut self) {
        self.release = None;
        self.stop.store(true, Ordering::SeqCst);
        // best effort: a connection wakes the blocked accept
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(thread) = self.thread.take() {
            // best effort: a server thread that panicked already failed the test that used it
            let _ = thread.join();
        }
    }
}

/// Accepts connections until told to stop, one thread each, and joins them on the way out.
fn accept_all(listener: &TcpListener, shared: &Arc<Shared>, stop: &AtomicBool) {
    let mut handlers = Vec::new();
    for index in 0.. {
        let Ok((stream, _)) = listener.accept() else {
            break;
        };
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let shared = Arc::clone(shared);
        handlers.push(std::thread::spawn(move || answer(stream, &shared, index)));
    }
    for handler in handlers {
        // best effort: a handler that panicked already failed the test that used the server
        let _ = handler.join();
    }
}

/// What a request asks for.
struct Ask {
    /// The first byte of a `Range`, `None` for a request without one.
    start: Option<usize>,
    /// The `If-Range` value, `None` for a request without one.
    if_range: Option<String>,
}

/// One connection: read the request, record it, and play the behavior it is due.
fn answer(mut stream: TcpStream, shared: &Shared, index: usize) {
    let Some(head) = read_head(&mut stream) else {
        return;
    };
    shared.seen.lock_recover().push(head.clone());
    let Some(behavior) = shared.behaviors.get(index).or(shared.behaviors.last()) else {
        return;
    };
    let ask = Ask {
        start: header(&head, "range").and_then(|range| range_start(&range)),
        if_range: header(&head, "if-range"),
    };
    let file = shared.body.lock_recover().clone();
    let reply = Reply::of(&file, &ask, shared.validators, behavior);
    // best effort: a client that gave up has nothing left to fail
    let _ = play(&mut stream, shared, behavior, &reply);
}

/// The `ETag` or `Last-Modified` header lines a server of this kind sends for `file`, and the value
/// a client can send back as `If-Range` (none for a weak tag, which cannot be used).
fn version_of(validators: Validators, file: &[u8]) -> (String, Option<String>) {
    let sum = file.iter().enumerate().fold(0u64, |sum, (index, byte)| {
        sum.wrapping_mul(31)
            .wrapping_add(u64::from(*byte) + u64::try_from(index).unwrap_or(0))
    });
    match validators {
        Validators::ETag => {
            let tag = format!("\"v{}-{sum:x}\"", file.len());
            (format!("ETag: {tag}\r\n"), Some(tag))
        }
        Validators::WeakETag => (format!("ETag: W/\"v{}-{sum:x}\"\r\n", file.len()), None),
        Validators::LastModified => {
            let seconds = sum % 86_400;
            let date = format!(
                "Thu, 01 Jan 2026 {:02}:{:02}:{:02} GMT",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            );
            (format!("Last-Modified: {date}\r\n"), Some(date))
        }
        Validators::Neither => (String::new(), None),
    }
}

/// The bytes of a head and of a body, as one answer to one request.
struct Reply {
    head: Vec<u8>,
    body: Vec<u8>,
}

impl Reply {
    /// The answer a server that honours `Range` and `If-Range` gives to `ask`; the other behaviors
    /// replace parts of it.
    fn of(file: &[u8], ask: &Ask, validators: Validators, behavior: &Behavior) -> Self {
        let total = file.len();
        let (lines, current) = version_of(validators, file);
        // A server that honours `If-Range` sends the whole file when the version is not the asked.
        let same_version = matches!(behavior, Behavior::IgnoresIfRange)
            || ask
                .if_range
                .as_ref()
                .is_none_or(|asked| current.as_ref() == Some(asked));
        let ranged = ask.start.filter(|from| *from > 0 && same_version);
        match (behavior, ranged) {
            (Behavior::Whole, _) | (_, None) => Self::whole(file, &lines, behavior),
            (Behavior::RefusesRange, Some(_)) => Self::unsatisfiable(),
            (_, Some(from)) if from >= total => Self::unsatisfiable(),
            (_, Some(from)) => Self {
                head: format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\
                     Content-Range: bytes {from}-{}/{total}\r\n{lines}Connection: close\r\n\r\n",
                    total - from,
                    total - 1,
                )
                .into_bytes(),
                body: file[from..].to_vec(),
            },
        }
    }

    fn unsatisfiable() -> Self {
        Self {
            head: b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\n\
                    Connection: close\r\n\r\n"
                .to_vec(),
            body: Vec::new(),
        }
    }

    fn whole(file: &[u8], lines: &str, behavior: &Behavior) -> Self {
        let length = if matches!(behavior, Behavior::Unannounced) {
            String::new()
        } else {
            format!("Content-Length: {}\r\n", file.len())
        };
        Self {
            head: format!("HTTP/1.1 200 OK\r\n{length}{lines}Connection: close\r\n\r\n")
                .into_bytes(),
            body: file.to_vec(),
        }
    }
}

/// What the behavior does with the reply.
fn play(
    stream: &mut TcpStream,
    shared: &Shared,
    behavior: &Behavior,
    reply: &Reply,
) -> std::io::Result<()> {
    let body = &reply.body;
    match behavior {
        Behavior::Raw(bytes) => stream.write_all(bytes),
        Behavior::Serve { cut } => {
            stream.write_all(&reply.head)?;
            stream.write_all(&body[..cut.map_or(body.len(), |cut| cut.min(body.len()))])
        }
        Behavior::CutThenReplace { cut, with } => {
            stream.write_all(&reply.head)?;
            stream.write_all(&body[..(*cut).min(body.len())])?;
            stream.flush()?;
            *shared.body.lock_recover() = with.clone();
            Ok(())
        }
        Behavior::Whole
        | Behavior::RefusesRange
        | Behavior::IgnoresIfRange
        | Behavior::Unannounced => {
            stream.write_all(&reply.head)?;
            stream.write_all(body)
        }
        Behavior::Dribble { chunk, gap } => {
            stream.write_all(&reply.head)?;
            for piece in body.chunks((*chunk).max(1)) {
                stream.write_all(piece)?;
                stream.flush()?;
                // negative assertion: bounded observation window. This sleep is the pace of a slow
                // link and waits for no event: nothing ends it early.
                std::thread::sleep(*gap);
            }
            Ok(())
        }
        Behavior::Silent { first } => {
            stream.write_all(&reply.head)?;
            stream.write_all(&body[..(*first).min(body.len())])?;
            stream.flush()?;
            wait_for_hangup(stream)
        }
        Behavior::Gated { first } => {
            let first = (*first).min(body.len());
            stream.write_all(&reply.head)?;
            stream.write_all(&body[..first])?;
            stream.flush()?;
            let gate = shared.release.lock_recover().take();
            if gate.is_some_and(|gate| gate.recv_timeout(PATIENCE).is_ok()) {
                stream.write_all(&body[first..])?;
            }
            Ok(())
        }
    }
}

/// Reads until the client closes the connection, or `PATIENCE` has passed.
fn wait_for_hangup(stream: &mut TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    let mut sink = [0u8; 256];
    while stream.read(&mut sink)? > 0 {}
    Ok(())
}

/// The head of one request, up to the blank line. `None` when the peer sent nothing.
fn read_head(stream: &mut TcpStream) -> Option<String> {
    stream.set_read_timeout(Some(PATIENCE)).ok()?;
    let mut text = Vec::new();
    let mut chunk = [0u8; 2048];
    while !text.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        text.extend_from_slice(&chunk[..read]);
    }
    Some(String::from_utf8_lossy(&text).into_owned())
}

/// The value of header `name` in a request head, whatever its case.
pub(in crate::product) fn header(head: &str, name: &str) -> Option<String> {
    head.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(found, _)| found.trim().eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim().to_owned())
}

/// The start of a `bytes=<start>-`.
fn range_start(range: &str) -> Option<usize> {
    range
        .strip_prefix("bytes=")?
        .split('-')
        .next()?
        .parse()
        .ok()
}

/// Waits until the part at `path` can be locked: the transfer that held it has let go.
///
/// This is a wait for an event and not a single look: another test of the same process may spawn
/// a program at this very moment, and a child between `fork` and `exec` holds a copy of every
/// descriptor of the process, the locked part's included, until it execs. The lock then goes a
/// moment after the transfer does. A lock that is never released fails the wait after `PATIENCE`.
pub(in crate::product) fn wait_until_free(path: &Path) {
    wait_until("the part to be unlocked", PATIENCE, || {
        Part::lock(path).is_ok_and(|held| held.is_some())
    });
}
