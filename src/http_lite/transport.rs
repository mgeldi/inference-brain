//! Connecting, and the write and read loops that hold one call to its deadline.
use super::parse::{Head, parse_head};
use super::{HttpError, Limits, Response};
use crate::platform::ipc::{UnixStream, connect_before, time_left};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How often a call with a cancel flag wakes from a blocked read or write to look at it.
const CANCEL_POLL: Duration = Duration::from_millis(100);
/// The longest a TCP connect waits, whatever the call's budget: a loopback port that has not
/// answered in this time will not.
const TCP_CONNECT_CAP: Duration = Duration::from_secs(2);
const READ_CHUNK: usize = 16 * 1024;

/// Where a call connects.
#[derive(Clone, Debug)]
pub(crate) enum Transport {
    /// The daemon's control socket.
    Unix(PathBuf),
    /// A backend's port on the loopback interface.
    Tcp(SocketAddr),
}

enum Stream {
    Unix(UnixStream),
    Tcp(TcpStream),
}

impl Stream {
    fn connect(transport: &Transport, deadline: Instant) -> Result<Self, HttpError> {
        match transport {
            Transport::Unix(path) => connect_before(path, deadline)
                .map(Self::Unix)
                .map_err(|error| connect_failed(error.to_string(), deadline)),
            Transport::Tcp(address) => {
                let wait = time_left(deadline)
                    .map_err(|_| HttpError::Timeout)?
                    .min(TCP_CONNECT_CAP);
                TcpStream::connect_timeout(address, wait)
                    .map(Self::Tcp)
                    .map_err(|error| tcp_connect_failed(address, &error, deadline))
            }
        }
    }

    fn read_chunk(&mut self, buffer: &mut [u8], budget: Duration) -> io::Result<usize> {
        match self {
            Self::Unix(stream) => {
                stream.set_read_timeout(Some(budget))?;
                stream.read(buffer)
            }
            Self::Tcp(stream) => {
                stream.set_read_timeout(Some(budget))?;
                stream.read(buffer)
            }
        }
    }

    fn write_chunk(&mut self, bytes: &[u8], budget: Duration) -> io::Result<usize> {
        match self {
            Self::Unix(stream) => {
                stream.set_write_timeout(Some(budget))?;
                stream.write(bytes)
            }
            Self::Tcp(stream) => {
                stream.set_write_timeout(Some(budget))?;
                stream.write(bytes)
            }
        }
    }

    /// Tells a control-socket server the request is complete. A TCP backend is not told: it
    /// may take a half-closed connection for a client that left and abandon the work.
    fn finish_request(&self) {
        if let Self::Unix(stream) = self {
            let _ = stream.shutdown(Shutdown::Write); // best effort: the reply is read regardless
        }
    }
}

/// `connect :<port>: <error>`, the text a backend's readiness poll has always recorded while
/// the port is not yet open; a refusal is [`HttpError::Refused`] with that same text.
pub(super) fn tcp_connect_failed(
    address: &SocketAddr,
    error: &io::Error,
    deadline: Instant,
) -> HttpError {
    let message = format!("connect :{}: {error}", address.port());
    match connect_failed(message, deadline) {
        HttpError::Connect(message) if error.kind() == ErrorKind::ConnectionRefused => {
            HttpError::Refused(message)
        }
        failure => failure,
    }
}

/// An error that arrives once the deadline is over is the deadline, not the connect.
fn connect_failed(message: String, deadline: Instant) -> HttpError {
    if Instant::now() >= deadline {
        HttpError::Timeout
    } else {
        HttpError::Connect(message)
    }
}

/// `timeout` from now; a span too large for an `Instant` is a year, as good as no limit.
fn deadline_after(timeout: Duration) -> Instant {
    let now = Instant::now();
    now.checked_add(timeout)
        .or_else(|| now.checked_add(Duration::from_secs(365 * 24 * 60 * 60)))
        .unwrap_or(now)
}

fn timed_out(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
}

fn peer_closed(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::BrokenPipe | ErrorKind::ConnectionReset
    )
}

fn check_cancelled(cancel: Option<&AtomicBool>) -> Result<(), HttpError> {
    if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
        return Err(HttpError::Cancelled);
    }
    Ok(())
}

/// Connects, sends `request` and reads the response, all inside `limits.timeout`.
pub(super) fn exchange(
    transport: &Transport,
    request: &[u8],
    limits: &Limits,
) -> Result<Response, HttpError> {
    let deadline = deadline_after(limits.timeout);
    let cancel = limits.cancel.as_deref();
    check_cancelled(cancel)?;
    let stream = Stream::connect(transport, deadline)?;
    let mut call = Call {
        stream,
        deadline,
        cancel,
    };
    let write_error = call.write_all(request)?;
    call.stream.finish_request();
    call.read_response(write_error, limits.max_response_bytes)
}

struct Call<'a> {
    stream: Stream,
    deadline: Instant,
    cancel: Option<&'a AtomicBool>,
}

impl Call<'_> {
    /// How long the next blocking read or write may last. It ends the call instead when the
    /// call was cancelled or its deadline passed.
    fn budget(&self) -> Result<Duration, HttpError> {
        check_cancelled(self.cancel)?;
        let left = time_left(self.deadline).map_err(|_| HttpError::Timeout)?;
        Ok(if self.cancel.is_some() {
            left.min(CANCEL_POLL)
        } else {
            left
        })
    }

    /// Writes all of `bytes`. A server that closed first (a 503 at its connection cap
    /// answers and hangs up without reading the request) is not a failure yet: its error
    /// is handed back so the reply can still be read.
    fn write_all(&mut self, bytes: &[u8]) -> Result<Option<HttpError>, HttpError> {
        let mut outgoing = bytes;
        while !outgoing.is_empty() {
            let budget = self.budget()?;
            match self.stream.write_chunk(outgoing, budget) {
                Ok(0) => {
                    return Err(HttpError::Write(io::Error::new(
                        ErrorKind::WriteZero,
                        "connection closed",
                    )));
                }
                Ok(written) => outgoing = &outgoing[written..],
                Err(error) if error.kind() == ErrorKind::Interrupted || timed_out(&error) => {}
                Err(error) if peer_closed(&error) => return Ok(Some(HttpError::Write(error))),
                Err(error) => return Err(HttpError::Write(error)),
            }
        }
        Ok(None)
    }

    fn read_response(
        &mut self,
        mut write_error: Option<HttpError>,
        max_response_bytes: usize,
    ) -> Result<Response, HttpError> {
        let mut reply = Reply::new(max_response_bytes);
        let mut buffer = [0_u8; READ_CHUNK];
        while self.read_more(&mut reply, &mut buffer, &mut write_error)? == Progress::More {}
        reply.finish()
    }

    /// One read into `reply`. `Complete` once the declared body is whole or the peer is done.
    fn read_more(
        &mut self,
        reply: &mut Reply,
        buffer: &mut [u8; READ_CHUNK],
        write_error: &mut Option<HttpError>,
    ) -> Result<Progress, HttpError> {
        let budget = self.budget()?;
        let room = reply.room().min(buffer.len());
        let read = match self.stream.read_chunk(&mut buffer[..room], budget) {
            Ok(read) => read,
            Err(error) if error.kind() == ErrorKind::Interrupted || timed_out(&error) => {
                return Ok(Progress::More);
            }
            // A peer that closed with unread request bytes resets the connection after
            // delivering its reply; `finish` rejects the reply if it is cut short.
            Err(error) if peer_closed(&error) && !reply.is_empty() => {
                return Ok(Progress::Complete);
            }
            Err(error) => return Err(write_error.take().unwrap_or(HttpError::Read(error))),
        };
        if read == 0 {
            if reply.is_empty()
                && let Some(error) = write_error.take()
            {
                return Err(error);
            }
            return Ok(Progress::Complete);
        }
        reply.push(&buffer[..read])
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Progress {
    More,
    Complete,
}

/// The bytes read so far, and the head once it has arrived.
struct Reply {
    raw: Vec<u8>,
    head: Option<Head>,
    max_response_bytes: usize,
}

impl Reply {
    fn new(max_response_bytes: usize) -> Self {
        Self {
            raw: Vec::with_capacity(max_response_bytes.min(64 * 1024)),
            head: None,
            max_response_bytes,
        }
    }

    fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    /// How many bytes the next read may take: up to one past the limit, so that going over
    /// it is seen without reading far beyond it.
    fn room(&self) -> usize {
        self.max_response_bytes
            .saturating_sub(self.raw.len())
            .saturating_add(1)
    }

    fn push(&mut self, chunk: &[u8]) -> Result<Progress, HttpError> {
        self.raw.extend_from_slice(chunk);
        if self.raw.len() > self.max_response_bytes {
            return Err(HttpError::TooLarge {
                limit: self.max_response_bytes,
            });
        }
        if self.head.is_none() {
            self.head = parse_head(&self.raw, self.max_response_bytes)?;
        }
        let Some(head) = self.head.as_ref() else {
            return Ok(Progress::More);
        };
        if head.ends_with_the_head() {
            return Ok(Progress::Complete);
        }
        let Some(expected) = head.expected_len else {
            return Ok(Progress::More);
        };
        match self.raw.len().cmp(&expected) {
            std::cmp::Ordering::Less => Ok(Progress::More),
            std::cmp::Ordering::Equal => Ok(Progress::Complete),
            std::cmp::Ordering::Greater => Err(HttpError::Malformed(
                "response exceeds declared Content-Length",
            )),
        }
    }

    /// The response, once the peer has closed or the declared body is complete.
    fn finish(mut self) -> Result<Response, HttpError> {
        let head = match self.head.take() {
            Some(head) => head,
            None => parse_head(&self.raw, self.max_response_bytes)?
                .ok_or(HttpError::Malformed("malformed HTTP response"))?,
        };
        if head
            .expected_len
            .is_some_and(|expected| self.raw.len() < expected)
        {
            return Err(HttpError::ClosedBeforeBody);
        }
        let mut body = self.raw.split_off(head.body_start);
        if head.ends_with_the_head() {
            // Whatever followed the head in the same read is not part of a reply without a body.
            body.clear();
        }
        Ok(Response {
            status: head.status,
            status_line: head.status_line,
            headers: head.headers,
            body,
        })
    }
}
