//! The socket of one client, between hyper and the network. It does two things hyper cannot be
//! asked to do.
//!
//! It replaces hyper's own answer to a request it cannot parse with the gateway's JSON error
//! (`raw_reply::rewrite_parse_error` knows what that answer looks like). hyper writes that answer
//! when it could not read a request, and never when it is answering one the service took, so the
//! socket counts the answers the service owes ([`Owed`]) and rewrites only while it owes none: a
//! backend's own empty 400 is the service's answer, however much it looks like hyper's.
//!
//! And it gives up on a client that stops reading. A write that the socket will not take starts a
//! clock; the client has [`Limits::response_stall_timeout`] to read a few KiB. After that the write
//! fails, hyper drops the connection and the answer with it, and the gateway goes on draining the
//! backend, so the model's place is released when the backend is done and not when the client
//! feels like reading. Without it a request of a few bytes and a client that never reads pin a place
//! on the model for as long as the client keeps the connection open.
//!
//! And it closes **lingering** (WIN-198): when hyper ends the connection, the write half is shut
//! after the last answer and what the client still sends is read and thrown away until it closes,
//! bounded by [`LINGER_TIME`] and [`LINGER_BYTES`]. An answer given before the request's body was
//! read — the 401 of a missing token, the 503 of a stopped port — leaves that body in the socket's
//! receive buffer, and a socket closed over unread bytes is reset: Windows then discards the answer
//! the client had not read yet, and the client sees a connection reset instead of the status.

use super::limits::{LINGER_BYTES, LINGER_TIME, RESPONSE_STALL_PROGRESS_BYTES};
use super::raw_reply::rewrite_parse_error;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::Sleep;

/// How many answers the service owes on a connection: requests it has taken and whose answer
/// hyper has not yet begun to write. The service counts a request in; the socket counts its answer
/// out when it sees its status line go by.
#[derive(Clone, Debug, Default)]
pub(super) struct Owed(Arc<AtomicUsize>);

impl Owed {
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// A request has been handed to the service.
    pub(super) fn owe(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    fn settle(&self) {
        // best effort: a count that is already zero has nothing to settle
        let _ = self
            .0
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |owed| {
                owed.checked_sub(1)
            });
    }

    fn is_owed(&self) -> bool {
        self.0.load(Ordering::SeqCst) > 0
    }
}

/// Whether `write` begins the final answer to a request: a status line of 200 or more. A 100
/// Continue is hyper's own, written before the answer.
fn begins_a_final_answer(write: &[u8]) -> bool {
    write
        .strip_prefix(b"HTTP/1.1 ")
        .and_then(|rest| rest.get(..3))
        .and_then(|code| std::str::from_utf8(code).ok())
        .and_then(|code| code.parse::<u16>().ok())
        .is_some_and(|code| code >= 200)
}

/// A client socket whose parse-error answers are the gateway's JSON errors and whose writes end
/// when the client does not read.
pub(super) struct ClientSocket<S> {
    inner: S,
    owed: Owed,
    /// The replacement being written. A socket takes bytes as it pleases, so a replacement may
    /// need several calls; hyper is told its own answer was written once all of it is.
    replacing: Option<Replacement>,
    /// The write in progress was looked at already, and is passed on as it is.
    passing: bool,
    stall: Stall,
    /// The lingering close, once the write half is shut.
    linger: Option<Linger>,
}

/// What a lingering close has left: its time and its bytes.
struct Linger {
    deadline: Pin<Box<Sleep>>,
    left: usize,
}

impl Linger {
    fn new() -> Self {
        Self {
            deadline: Box::pin(tokio::time::sleep(LINGER_TIME)),
            left: LINGER_BYTES,
        }
    }

    /// Reads and throws away what `inner` still has, until it ends, fails, or the bound is out.
    fn drain<S: AsyncRead + Unpin>(
        &mut self,
        inner: &mut S,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<()>> {
        let mut scratch = [0_u8; 8192];
        loop {
            if self.left == 0 || self.deadline.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Ok(()));
            }
            let mut buf = ReadBuf::new(&mut scratch);
            match Pin::new(&mut *inner).poll_read(cx, &mut buf) {
                Poll::Ready(Ok(())) if buf.filled().is_empty() => return Poll::Ready(Ok(())),
                Poll::Ready(Ok(())) => self.left = self.left.saturating_sub(buf.filled().len()),
                // A client that reset its side has nothing left to read: the close is done.
                Poll::Ready(Err(_)) => return Poll::Ready(Ok(())),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

struct Replacement {
    bytes: Vec<u8>,
    written: usize,
    /// How many bytes of hyper's answer the replacement stands for.
    stands_for: usize,
}

/// The clock of a write that the socket will not take.
struct Stall {
    limit: Duration,
    running: Option<Running>,
}

struct Running {
    sleep: Pin<Box<Sleep>>,
    /// What the client has taken since the clock started.
    taken: usize,
}

impl Stall {
    /// The socket would not take the write. `Pending` while the client has time, an error when it
    /// has none.
    fn would_block(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<usize>> {
        let limit = self.limit;
        let running = self.running.get_or_insert_with(|| Running {
            sleep: Box::pin(tokio::time::sleep(limit)),
            taken: 0,
        });
        match running.sleep.as_mut().poll(cx) {
            Poll::Ready(()) => Poll::Ready(Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the client stopped reading",
            ))),
            Poll::Pending => Poll::Pending,
        }
    }

    /// The socket took `count` bytes. A client that has taken enough since the clock started is
    /// reading, and the clock is stopped; one that takes a few bytes at a time runs it out.
    fn took(&mut self, count: usize) {
        if let Some(running) = self.running.as_mut() {
            running.taken = running.taken.saturating_add(count);
            if running.taken >= RESPONSE_STALL_PROGRESS_BYTES {
                self.running = None;
            }
        }
    }
}

impl<S> ClientSocket<S> {
    pub(super) fn new(inner: S, owed: Owed, stall_limit: Duration) -> Self {
        Self {
            inner,
            owed,
            replacing: None,
            passing: false,
            stall: Stall {
                limit: stall_limit,
                running: None,
            },
            linger: None,
        }
    }
}

impl<S: AsyncWrite + Unpin> ClientSocket<S> {
    /// Writes `bytes` to the socket under the stall clock.
    fn write_through(&mut self, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        match Pin::new(&mut self.inner).poll_write(cx, bytes) {
            Poll::Ready(Ok(count)) => {
                self.stall.took(count);
                Poll::Ready(Ok(count))
            }
            Poll::Ready(Err(error)) => Poll::Ready(Err(error)),
            Poll::Pending => self.stall.would_block(cx),
        }
    }

    /// What to do with a write that begins, or is a retry of one that began, here.
    fn decide(&mut self, write: &[u8]) {
        if self.replacing.is_some() || self.passing {
            return;
        }
        if self.owed.is_owed() {
            if begins_a_final_answer(write) {
                self.owed.settle();
            }
            self.passing = true;
        } else if let Some(bytes) = rewrite_parse_error(write) {
            self.replacing = Some(Replacement {
                bytes,
                written: 0,
                stands_for: write.len(),
            });
        } else {
            self.passing = true;
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for ClientSocket<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_read(cx, buf)
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for ClientSocket<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        this.decide(buf);
        while let Some(replacement) = this.replacing.take() {
            let Replacement {
                bytes,
                written,
                stands_for,
            } = replacement;
            if written == bytes.len() {
                return Poll::Ready(Ok(stands_for.min(buf.len())));
            }
            let polled = this.write_through(cx, &bytes[written..]);
            let count = match polled {
                Poll::Ready(Ok(0)) => return Poll::Ready(Err(io::ErrorKind::WriteZero.into())),
                Poll::Ready(Ok(count)) => count,
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Pending => {
                    this.replacing = Some(Replacement {
                        bytes,
                        written,
                        stands_for,
                    });
                    return Poll::Pending;
                }
            };
            this.replacing = Some(Replacement {
                bytes,
                written: written + count,
                stands_for,
            });
        }
        let polled = this.write_through(cx, buf);
        // A write that is passed on is one decision, however many calls the socket takes for it.
        this.passing = polled.is_pending();
        polled
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    /// The write half is shut after the last answer, and then the close lingers: what the client
    /// still sends is read and dropped, within its bound, so the socket is not reset over unread
    /// bytes and the answer reaches the client.
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.linger.is_none() {
            match Pin::new(&mut this.inner).poll_shutdown(cx) {
                Poll::Ready(Ok(())) => this.linger = Some(Linger::new()),
                other => return other,
            }
        }
        match this.linger.as_mut() {
            Some(linger) => linger.drain(&mut this.inner, cx),
            None => Poll::Ready(Ok(())),
        }
    }

    /// hyper then writes each answer as one buffer, which is what [`rewrite_parse_error`] reads;
    /// with vectored writes it would hand over a head and its body in pieces.
    fn is_write_vectored(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::PATIENCE;

    const BARE_400: &[u8] = b"HTTP/1.1 400 Bad Request\r\nconnection: close\r\ncontent-length: 0\r\ndate: Sun, 25 Oct 2026 21:46:55 GMT\r\n\r\n";
    const LONG: Duration = Duration::from_secs(3600);

    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).unwrap()
    }

    /// A socket that takes at most `most` bytes per write, and says `Pending` once between
    /// writes, like a full send buffer. With `never`, it takes nothing: the client is not reading.
    struct Slow {
        written: Vec<u8>,
        most: usize,
        ready: bool,
        never: bool,
    }
    impl AsyncWrite for Slow {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<io::Result<usize>> {
            if self.never {
                return Poll::Pending;
            }
            if !std::mem::replace(&mut self.ready, true) {
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
            self.ready = false;
            let count = buf.len().min(self.most);
            self.written.extend_from_slice(&buf[..count]);
            Poll::Ready(Ok(count))
        }
        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    /// The client of these sockets sends nothing more: a read is the end of its stream.
    impl AsyncRead for Slow {
        fn poll_read(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            _: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
    }

    /// One `poll_write` of `write` on `socket`, as hyper makes it; what it reports.
    fn write_once(
        runtime: &tokio::runtime::Runtime,
        socket: &mut ClientSocket<Slow>,
        write: &[u8],
    ) -> io::Result<usize> {
        // A write that never ends fails the test after `PATIENCE`; it does not hang it.
        runtime
            .block_on(async {
                tokio::time::timeout(
                    PATIENCE,
                    std::future::poll_fn(|cx| Pin::new(&mut *socket).poll_write(cx, write)),
                )
                .await
            })
            .expect("the write did not end")
    }

    fn socket(most: usize, owed: &Owed) -> ClientSocket<Slow> {
        ClientSocket::new(
            Slow {
                written: Vec::new(),
                most,
                ready: false,
                never: false,
            },
            owed.clone(),
            LONG,
        )
    }

    #[test]
    fn a_replacement_the_socket_takes_in_pieces_is_reported_as_one_write() {
        let mut socket = socket(7, &Owed::new());
        let runtime = runtime();

        let reported = write_once(&runtime, &mut socket, BARE_400).unwrap();

        // hyper is told its own answer was written in full; the socket got the JSON instead.
        assert_eq!(reported, BARE_400.len());
        assert!(socket.replacing.is_none());
        let sent = text(socket.inner.written.clone());
        assert!(
            sent.starts_with("HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\n"),
            "{sent}"
        );
        assert!(
            sent.ends_with(r#""type":"inference_gateway","code":"invalid_request"}}"#),
            "{sent}"
        );
    }

    #[test]
    fn everything_else_is_written_as_it_is() {
        let mut socket = socket(1000, &Owed::new());
        let runtime = runtime();
        let ordinary = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok";

        let reported = write_once(&runtime, &mut socket, ordinary).unwrap();

        assert_eq!(reported, ordinary.len());
        assert_eq!(socket.inner.written, ordinary);
    }

    #[test]
    fn an_answer_the_service_owes_is_never_taken_for_one_of_hyper() {
        let owed = Owed::new();
        let mut socket = socket(1000, &owed);
        let runtime = runtime();
        owed.owe();

        // The service answered with a bare 400 of its own, as a backend may.
        write_once(&runtime, &mut socket, BARE_400).unwrap();

        assert_eq!(socket.inner.written, BARE_400);
        assert!(!owed.is_owed(), "the answer was counted out");
    }

    #[test]
    fn a_100_continue_is_not_the_answer_and_leaves_the_debt_alone() {
        let owed = Owed::new();
        let mut socket = socket(1000, &owed);
        let runtime = runtime();
        owed.owe();

        write_once(&runtime, &mut socket, b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
        assert!(owed.is_owed());
        write_once(&runtime, &mut socket, BARE_400).unwrap();

        assert!(socket.inner.written.ends_with(BARE_400));
        assert!(!owed.is_owed());
    }

    #[test]
    fn once_the_answers_are_all_written_hypers_own_is_rewritten_again() {
        let owed = Owed::new();
        let mut socket = socket(1000, &owed);
        let runtime = runtime();
        owed.owe();
        write_once(
            &runtime,
            &mut socket,
            b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n",
        )
        .unwrap();

        // The next request on the connection could not be read.
        write_once(&runtime, &mut socket, BARE_400).unwrap();

        let sent = text(socket.inner.written.clone());
        assert!(sent.contains("content-type: application/json"), "{sent}");
    }

    #[test]
    fn an_answer_that_waits_for_the_socket_is_decided_once() {
        let owed = Owed::new();
        // The socket takes the answer in pieces: the retry after each `Pending` is the same write.
        let mut socket = socket(10, &owed);
        let runtime = runtime();
        owed.owe();

        write_once(&runtime, &mut socket, BARE_400).unwrap();

        // Not rewritten on the retry, although the debt was counted out on the first call.
        assert_eq!(&socket.inner.written[..10], &BARE_400[..10]);
        assert!(!text(socket.inner.written.clone()).contains("application/json"));
    }

    #[test]
    fn a_client_that_takes_nothing_has_its_write_failed_when_the_clock_runs_out() {
        let runtime = runtime();
        let mut socket = ClientSocket::new(
            Slow {
                written: Vec::new(),
                most: 1000,
                ready: false,
                never: true,
            },
            Owed::new(),
            Duration::from_millis(30),
        );

        let error = write_once(&runtime, &mut socket, b"HTTP/1.1 200 OK\r\n\r\nhello").unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn a_client_that_reads_enough_stops_the_clock_and_one_that_reads_a_little_does_not() {
        let mut stall = Stall {
            limit: LONG,
            running: None,
        };
        let runtime = runtime();
        runtime.block_on(async {
            let waker = noop_waker();
            let mut cx = Context::from_waker(&waker);
            assert!(stall.would_block(&mut cx).is_pending());
            assert!(stall.running.is_some());

            stall.took(RESPONSE_STALL_PROGRESS_BYTES - 1);
            assert!(stall.running.is_some(), "a few bytes do not make a reader");
            stall.took(1);
            assert!(stall.running.is_none(), "enough bytes do");
        });
    }

    fn noop_waker() -> std::task::Waker {
        struct Nobody;
        impl std::task::Wake for Nobody {
            fn wake(self: Arc<Self>) {}
        }
        std::task::Waker::from(Arc::new(Nobody))
    }

    /// WIN-198: an answer given before the request's body was read reaches the client. The server
    /// writes its refusal without reading a byte of the 4 MiB body and closes; the lingering close
    /// reads the rest of the body away, so the socket is not reset over unread bytes and the
    /// client, which sends its whole body before it reads, reads the status.
    #[test]
    fn a_refusal_given_before_the_body_was_read_reaches_the_client() {
        use std::io::{Read, Write};
        use tokio::io::AsyncWriteExt;
        const REFUSAL: &[u8] =
            b"HTTP/1.1 401 Unauthorized\r\nconnection: close\r\ncontent-length: 0\r\n\r\n";
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let address = listener.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(address).unwrap();
            stream.set_read_timeout(Some(PATIENCE)).unwrap();
            stream.set_write_timeout(Some(PATIENCE)).unwrap();
            let body = vec![b'x'; 4 * 1024 * 1024];
            let head = format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&body).unwrap();
            let mut answer = Vec::new();
            stream.read_to_end(&mut answer).unwrap();
            answer
        });
        runtime.block_on(async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = ClientSocket::new(stream, Owed::new(), LONG);
            socket.write_all(REFUSAL).await.unwrap();
            tokio::time::timeout(PATIENCE, socket.shutdown())
                .await
                .expect("the lingering close is bounded")
                .unwrap();
        });
        let answer = client.join().expect("the client was not reset");
        assert_eq!(answer, REFUSAL);
    }
}
