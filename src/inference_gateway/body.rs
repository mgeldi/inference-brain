//! The request body, read whole before the request is admitted.
//!
//! Admission counts the requests the model has to serve, so only a request that has been received
//! in full may take a place in its queue: a client that sends a body slowly, or stops sending it,
//! holds a connection (which is capped) and nothing else. What it has sent is memory, so a body
//! reserves its bytes from the gateway's budget for all bodies (`budget`) before the first of them
//! is read, and a request that does not fit is turned away: one refused before its body begins is
//! turned away unread, and the copy a route splices out of a body it has read is refused with no
//! copy made. The size limit is checked
//! twice: on the `Content-Length` the client declares, before a byte is read, and on the bytes that
//! arrive, which is all there is to check for a chunked body. A client that goes away before the
//! body is complete is not an error of the request: it is told apart
//! ([`GatewayError::ClientDisconnected`]) and nothing is sent back to it. [`budget_notice`] is
//! what the event log says about a body the budget would not take.

use super::ConnectionContext;
use super::budget::{BodyBudget, Reservation};
use super::error::{GatewayError, is_disconnect};
use super::limits::Limits;
use http_body_util::{BodyExt, LengthLimitError, Limited};
use hyper::body::{Body, Bytes, Frame};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

type BoxedError = Box<dyn std::error::Error + Send + Sync>;

/// How much more room a body of undeclared length asks the allocator and the budget for each time
/// it is full. A declared length is allocated, and paid for, once.
const GROWTH_STEP: usize = 1024 * 1024;

fn as_u64(limit: usize) -> u64 {
    u64::try_from(limit).unwrap_or(u64::MAX)
}

/// Refuses a body that declares more than `limit` bytes, before any of it is read.
pub(super) fn refuse_declared<B: Body>(body: &B, limit: usize) -> Result<(), GatewayError> {
    if body.size_hint().lower() > as_u64(limit) {
        return Err(GatewayError::BodyTooLarge {
            limit: as_u64(limit),
        });
    }
    Ok(())
}

/// The whole body and the reservation that pays for it, within the size limit, the deadline for
/// all of it and the longest pause between two of its pieces. `peer` is the remote address whose
/// share of the budget the body counts against, none for a client on this machine. The reservation is made for the
/// declared length before anything is read, so a body that does not fit is never read; one without
/// a declared length reserves as it arrives.
pub(super) async fn read_body<B>(
    body: B,
    limits: &Limits,
    budget: &Arc<BodyBudget>,
    peer: Option<IpAddr>,
) -> Result<(Bytes, Reservation), GatewayError>
where
    B: Body<Data = Bytes> + Unpin,
    B::Error: Into<BoxedError>,
{
    let declared = usize::try_from(body.size_hint().lower())
        .unwrap_or(usize::MAX)
        .min(limits.body_bytes);
    let buffer = Buffer::new(
        budget.reserve_for(declared, peer)?,
        declared,
        limits.body_bytes,
    );
    let body = Limited::new(body, limits.body_bytes);
    tokio::time::timeout(
        limits.body_timeout,
        collect(body, limits.body_idle_timeout, buffer, limits.body_bytes),
    )
    .await
    .map_err(|_| GatewayError::UploadTimedOut)?
}

/// The bytes received so far, with the reservation that covers the room they take. The room is
/// asked for in the allocator exactly as it is paid for in the budget, so a vector that doubles
/// can never take twice what was reserved.
struct Buffer {
    bytes: Vec<u8>,
    reservation: Reservation,
    declared: usize,
    limit: usize,
}

impl Buffer {
    fn new(reservation: Reservation, declared: usize, limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            reservation,
            declared,
            limit,
        }
    }

    fn push(&mut self, data: &[u8]) -> Result<(), GatewayError> {
        let spare = self.bytes.capacity() - self.bytes.len();
        if spare < data.len() {
            // The first piece of a declared body gets room for all of it, which the reservation
            // already pays for; the pieces of any other, a step at a time, and never beyond the
            // limit of a body.
            let room = if self.bytes.capacity() == 0 && self.declared > 0 {
                self.declared
            } else {
                GROWTH_STEP.min(self.limit.saturating_sub(self.bytes.len()))
            }
            .max(data.len());
            self.reservation
                .cover(self.bytes.len().saturating_add(room))?;
            self.bytes
                .try_reserve_exact(room)
                .map_err(|_| GatewayError::BodyBufferFull)?;
            self.reservation.cover(self.bytes.capacity())?;
        }
        self.bytes.extend_from_slice(data);
        Ok(())
    }

    fn finish(self) -> (Bytes, Reservation) {
        (Bytes::from(self.bytes), self.reservation)
    }
}

async fn collect<B>(
    mut body: Limited<B>,
    idle: Duration,
    mut buffer: Buffer,
    limit: usize,
) -> Result<(Bytes, Reservation), GatewayError>
where
    B: Body<Data = Bytes> + Unpin,
    B::Error: Into<BoxedError>,
{
    loop {
        let next = tokio::time::timeout(idle, body.frame())
            .await
            .map_err(|_| GatewayError::UploadTimedOut)?;
        match next {
            None => return Ok(buffer.finish()),
            Some(Ok(frame)) => append(&mut buffer, frame)?,
            Some(Err(error)) => return Err(failure(error, limit)),
        }
    }
}

fn append(buffer: &mut Buffer, frame: Frame<Bytes>) -> Result<(), GatewayError> {
    // Trailers carry nothing the backend is sent.
    match frame.into_data() {
        Ok(data) => buffer.push(&data),
        Err(_trailers) => Ok(()),
    }
}

/// What a body that could not be read says about the request: it is over the limit, the client
/// went away, or what it sent is not a body.
fn failure(error: BoxedError, limit: usize) -> GatewayError {
    if error.is::<LengthLimitError>() {
        GatewayError::BodyTooLarge {
            limit: as_u64(limit),
        }
    } else if is_disconnect(error.as_ref()) {
        GatewayError::ClientDisconnected
    } else {
        GatewayError::BodyUnreadable(error)
    }
}

/// What the event log says when a request was turned away for want of room in the budget: the
/// sentence names the cap, and which of the two it is. The request was refused before it asked for
/// more than it holds: a body not yet read, or the copy a route did not make.
pub(super) fn budget_notice(error: &GatewayError, context: &ConnectionContext) -> Option<String> {
    let (holder, bytes) = match error {
        GatewayError::BodyBufferFull => ("holds", context.limits.body_budget),
        GatewayError::BodyShareFull => ("holds, for one address,", context.limits.body_peer_budget),
        _ => return None,
    };
    Some(format!(
        "public inference port {} {holder} {bytes} bytes of request bodies, all it may; \
         a request was turned away for want of room",
        context.public
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inference_gateway::relay::ChannelBody;
    use crate::testkit::PATIENCE;
    use http_body_util::Full;
    use std::io;
    use tokio::sync::mpsc;

    fn limits(body_bytes: usize, idle: Duration, total: Duration) -> Limits {
        Limits {
            body_bytes,
            body_idle_timeout: idle,
            body_timeout: total,
            ..Limits::DEFAULT
        }
    }

    const LONG: Duration = Duration::from_secs(3600);

    /// A budget that is no obstacle.
    fn ample() -> Arc<BodyBudget> {
        BodyBudget::new(1 << 30)
    }

    async fn read<B>(body: B, limits: &Limits) -> Result<Bytes, GatewayError>
    where
        B: Body<Data = Bytes> + Unpin,
        B::Error: Into<BoxedError>,
    {
        read_body(body, limits, &ample(), None)
            .await
            .map(|(bytes, _)| bytes)
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
    }

    /// Runs `future` to its end. A read that never ends fails the test after `PATIENCE`; it does
    /// not hang it.
    fn finish<T>(
        runtime: &tokio::runtime::Runtime,
        future: impl std::future::Future<Output = T>,
    ) -> T {
        runtime
            .block_on(async { tokio::time::timeout(PATIENCE, future).await })
            .expect("the read did not end")
    }

    fn run<T>(future: impl std::future::Future<Output = T>) -> T {
        finish(&runtime(), future)
    }

    /// A body the test feeds by hand: send frames, an error, or nothing at all.
    fn feed() -> (mpsc::Sender<Result<Frame<Bytes>, BoxedError>>, ChannelBody) {
        let (tx, receiver) = mpsc::channel(16);
        (
            tx,
            ChannelBody {
                receiver,
                finished: None,
            },
        )
    }

    fn data(bytes: &'static [u8]) -> Result<Frame<Bytes>, BoxedError> {
        Ok(Frame::data(Bytes::from_static(bytes)))
    }

    #[test]
    fn a_declared_length_over_the_limit_is_refused_before_anything_is_read() {
        let body = Full::new(Bytes::from(vec![0u8; 65]));
        assert!(matches!(
            refuse_declared(&body, 64),
            Err(GatewayError::BodyTooLarge { limit: 64 })
        ));
        assert!(refuse_declared(&Full::new(Bytes::from(vec![0u8; 64])), 64).is_ok());
        // A chunked body declares nothing, so there is nothing to refuse yet.
        let (_tx, chunked) = feed();
        assert!(refuse_declared(&chunked, 0).is_ok());
    }

    #[test]
    fn the_pieces_of_a_body_come_back_as_one() {
        let (tx, body) = feed();
        tx.try_send(data(b"hello ")).unwrap();
        tx.try_send(data(b"world")).unwrap();
        drop(tx);

        let received = run(read(body, &limits(64, LONG, LONG))).unwrap();

        assert_eq!(received.as_ref(), b"hello world");
    }

    #[test]
    fn a_body_at_the_limit_is_read_and_one_byte_more_is_refused() {
        let at = Full::new(Bytes::from(vec![7u8; 64]));
        assert_eq!(run(read(at, &limits(64, LONG, LONG))).unwrap().len(), 64);

        let (tx, over) = feed();
        tx.try_send(data(b"0123456789")).unwrap();
        tx.try_send(data(b"0123456789")).unwrap();
        let error = run(read(over, &limits(15, LONG, LONG))).unwrap_err();

        assert!(
            matches!(error, GatewayError::BodyTooLarge { limit: 15 }),
            "{error:?}"
        );
    }

    #[test]
    fn a_client_that_goes_away_mid_body_is_a_disconnect_and_not_a_413() {
        for kind in [
            io::ErrorKind::UnexpectedEof,
            io::ErrorKind::ConnectionReset,
            io::ErrorKind::BrokenPipe,
        ] {
            let (tx, body) = feed();
            tx.try_send(data(b"part")).unwrap();
            tx.try_send(Err(Box::new(io::Error::from(kind)))).unwrap();

            let error = run(read(body, &limits(64, LONG, LONG))).unwrap_err();

            assert!(
                matches!(error, GatewayError::ClientDisconnected),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_body_that_is_broken_is_a_bad_request() {
        let (tx, body) = feed();
        tx.try_send(Err(Box::new(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid chunk size",
        ))))
        .unwrap();

        let error = run(read(body, &limits(64, LONG, LONG))).unwrap_err();

        assert!(
            matches!(error, GatewayError::BodyUnreadable(_)),
            "{error:?}"
        );
        assert_eq!(error.status(), 400);
    }

    #[test]
    fn a_body_that_stalls_times_out() {
        // Nothing is ever sent, and the sender stays open: the body neither ends nor fails.
        let (_tx, body) = feed();

        let error = run(read(body, &limits(64, Duration::from_millis(20), LONG))).unwrap_err();

        assert!(matches!(error, GatewayError::UploadTimedOut), "{error:?}");
    }

    #[test]
    fn a_body_that_trickles_runs_into_the_deadline_for_all_of_it() {
        let (tx, body) = feed();
        let runtime = runtime();
        // A byte every few milliseconds never idles for long, and never finishes.
        runtime.spawn(async move {
            while tx.send(data(b"x")).await.is_ok() {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });

        let error = finish(
            &runtime,
            read(body, &limits(usize::MAX, LONG, Duration::from_millis(60))),
        )
        .unwrap_err();

        assert!(matches!(error, GatewayError::UploadTimedOut), "{error:?}");
    }

    #[test]
    fn a_body_that_does_not_fit_the_budget_is_refused_before_a_byte_of_it_is_read() {
        let budget = BodyBudget::new(64);
        // 65 bytes declared: the reservation fails first, and the body is never polled.
        let declared = Full::new(Bytes::from(vec![1u8; 65]));
        let error = run(read_body(
            declared,
            &limits(1024, LONG, LONG),
            &budget,
            None,
        ))
        .unwrap_err();
        assert!(matches!(error, GatewayError::BodyBufferFull), "{error:?}");
        assert_eq!(error.status(), 503);
        // An undeclared length cannot be known, so the room for its first piece is what is refused.
        let (tx, chunked) = feed();
        tx.try_send(data(b"x")).unwrap();
        let budget = BodyBudget::new(8);
        let error = run(read_body(chunked, &limits(1024, LONG, LONG), &budget, None)).unwrap_err();
        assert!(matches!(error, GatewayError::BodyBufferFull), "{error:?}");
        assert_eq!(budget.in_use(), 0, "a refused body keeps nothing");
    }

    /// A body that declares a length and then says nothing at all.
    struct Silent(u64);
    impl Body for Silent {
        type Data = Bytes;
        type Error = io::Error;

        fn poll_frame(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<Frame<Bytes>, io::Error>>> {
            std::task::Poll::Pending
        }

        fn size_hint(&self) -> hyper::body::SizeHint {
            hyper::body::SizeHint::with_exact(self.0)
        }
    }

    #[test]
    fn a_declared_body_that_does_not_fit_is_refused_while_it_is_still_silent() {
        let budget = BodyBudget::new(64);

        // Nothing of the body ever arrives: only the declared length can have refused it.
        let error = run(read_body(
            Silent(65),
            &limits(1024, LONG, LONG),
            &budget,
            None,
        ))
        .unwrap_err();

        assert!(matches!(error, GatewayError::BodyBufferFull), "{error:?}");
        assert_eq!(budget.in_use(), 0);
    }

    #[test]
    fn a_body_pays_for_its_room_while_it_is_held_and_gives_it_back_after() {
        let budget = BodyBudget::new(100);

        let (bytes, held) = run(read_body(
            Full::new(Bytes::from(vec![7u8; 40])),
            &limits(64, LONG, LONG),
            &budget,
            None,
        ))
        .unwrap();

        assert_eq!(bytes.len(), 40);
        assert_eq!(budget.in_use(), 40);
        drop((bytes, held));
        assert_eq!(budget.in_use(), 0);
    }

    #[test]
    fn bodies_that_are_held_together_cannot_pass_the_budget() {
        let budget = BodyBudget::new(100);
        let one = || Full::new(Bytes::from(vec![7u8; 40]));
        let first = run(read_body(one(), &limits(64, LONG, LONG), &budget, None)).unwrap();
        let second = run(read_body(one(), &limits(64, LONG, LONG), &budget, None)).unwrap();

        let third = run(read_body(one(), &limits(64, LONG, LONG), &budget, None));

        assert!(matches!(third, Err(GatewayError::BodyBufferFull)));
        assert_eq!(budget.in_use(), 80);
        // The place of the first is the third's, once the first has gone.
        drop(first);
        assert!(run(read_body(one(), &limits(64, LONG, LONG), &budget, None)).is_ok());
        drop(second);
    }

    #[test]
    fn a_body_of_undeclared_length_is_paid_for_by_room_and_never_beyond_its_limit() {
        let budget = BodyBudget::new(1 << 30);
        let (tx, body) = feed();
        tx.try_send(data(b"0123456789")).unwrap();
        drop(tx);

        let (bytes, held) = run(read_body(body, &limits(64, LONG, LONG), &budget, None)).unwrap();

        // Room for up to a step was asked for, but a body is never given more room than its limit.
        assert_eq!(bytes.len(), 10);
        assert_eq!(budget.in_use(), 64);
        drop((bytes, held));
        assert_eq!(budget.in_use(), 0);
    }

    #[test]
    fn a_body_counts_against_the_share_of_its_address_and_not_for_a_local_client() {
        let budget = BodyBudget::with_share(1 << 20, 100);
        let address = IpAddr::from([10, 0, 0, 9]);
        let body = || Full::new(Bytes::from(vec![7u8; 60]));
        let first = run(read_body(
            body(),
            &limits(64, LONG, LONG),
            &budget,
            Some(address),
        ))
        .unwrap();

        // 60 and 60 are over the share of 100, and nowhere near the whole budget.
        let second = run(read_body(
            body(),
            &limits(64, LONG, LONG),
            &budget,
            Some(address),
        ));
        assert!(
            matches!(second, Err(GatewayError::BodyShareFull)),
            "{second:?}"
        );
        // The same body from this machine, or from another address, is not held to it.
        assert!(run(read_body(body(), &limits(64, LONG, LONG), &budget, None)).is_ok());
        assert!(
            run(read_body(
                body(),
                &limits(64, LONG, LONG),
                &budget,
                Some(IpAddr::from([10, 0, 0, 8]))
            ))
            .is_ok()
        );
        drop(first);
        assert_eq!(budget.held_by(address), 0);
    }

    #[test]
    fn a_body_that_ends_badly_gives_its_reservation_back() {
        let budget = BodyBudget::new(1 << 30);
        let (tx, body) = feed();
        tx.try_send(data(b"part")).unwrap();
        tx.try_send(Err(Box::new(io::Error::from(io::ErrorKind::UnexpectedEof))))
            .unwrap();

        let error = run(read_body(body, &limits(64, LONG, LONG), &budget, None)).unwrap_err();

        assert!(matches!(error, GatewayError::ClientDisconnected));
        assert_eq!(budget.in_use(), 0);
    }
}
