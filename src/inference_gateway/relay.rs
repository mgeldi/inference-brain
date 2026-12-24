//! The relay of a backend's answer to the client: the body the client reads, the drain that keeps
//! the request's place on the model until the backend has finished, and the frame pass-through.
//!
//! Nothing is buffered here. Every frame the backend sent reaches the client as it came, which is
//! the rule of a streamed request: `routing`'s verified path reads the one answer it can hold
//! whole, and every other answer — a stream, a body of no declared length, a refusal of the
//! backend's own — runs through [`relay_frames`] and is relayed as it arrives.
//!
//! A client that walks away cancels its request: after [`CLIENT_LEFT_GRACE`] the connection to the
//! backend is closed, which is how an engine learns to stop, and then the place on the model is
//! given back. Reading on to the backend's end kept a model with one slot busy with an answer
//! nobody wanted, and the next request waited for it. While the client is there, only the
//! backend's upstream EOF releases the place. A body that ends in a transport error makes that
//! place *uncertain* ([`RequestPermit::uncertain`]), which blocks an automatic unload until an
//! explicit launch; a cancelled one does not, because the gateway itself ended it.
//!
//! Locks: none. The permit, the slot the ledger gave the request, the task driving the backend
//! connection, and the conversation the host prepared are values this module owns for the life of
//! the response. The host hook that completes
//! a conversation runs on a blocking thread, after the response ended, and its failure is not a
//! failure of an answer that was already delivered.

use super::Error;
use super::counters::Metered;
use super::forward::{Completion, Driver};
use super::limits::CLIENT_LEFT_GRACE;
use super::slots::Ticket;
use crate::hibernation::RequestPermit;
use http_body_util::BodyExt;
use hyper::body::{Body, Bytes, Frame, Incoming};
use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::task::{Context, Poll};
use tokio::sync::mpsc;

/// Streams a backend response to the client and keeps the request's permit until the backend has
/// finished, or until its connection is closed because the client left.
pub(super) struct ResponseDrain {
    pub(super) incoming: Incoming,
    pub(super) tx: mpsc::Sender<Result<Frame<Bytes>, Error>>,
    pub(super) permit: Option<RequestPermit>,
    /// The slot this request holds. It goes back at the backend's EOF, where the proof that the
    /// model stopped computing is, or once the connection of a cancelled request is closed. The permit travels on past it — to the end of the downstream
    /// and the host's completion — so the two lifetimes are **not** the same, and the gate's
    /// serial rule is what covers the gap (M-4, R-9).
    pub(super) slot: Option<Ticket>,
    pub(super) driver: Driver,
    pub(super) finished: tokio::sync::oneshot::Receiver<()>,
    pub(super) completion: Option<Completion>,
    /// The request's count, settled at the backend's EOF: finished when the body ended cleanly,
    /// failed when it ended in a transport error or the client left before it (`counters`).
    pub(super) metered: Option<Metered>,
}

impl ResponseDrain {
    pub(super) async fn run(self) {
        let Self {
            mut incoming,
            tx,
            permit,
            slot,
            driver,
            finished,
            completion,
            mut metered,
        } = self;
        let relayed = relay_frames(&mut incoming, &tx, permit.as_ref(), metered.as_mut());
        let clean = unless(relayed, client_left(&tx)).await.unwrap_or(false);
        drop(tx);
        drop(incoming);
        // The backend's end, or the client's: the connection is closed before the slot is free, so
        // the next in line never meets a model that was not told to stop.
        driver.close().await;
        drop(slot);
        if let Some(metered) = metered.filter(|_| clean) {
            metered.complete();
        }
        // best effort: a dropped sender also means the body ended
        let _ = finished.await;
        if let Some(permit) = permit.as_ref().filter(|permit| permit.is_current())
            && let Some(Completion { host, prepared }) = completion
            && let Some(host) = host.upgrade()
        {
            let epoch = permit.epoch();
            // best effort: a panic in the host hook must not fail a response that was already delivered
            let _ =
                tokio::task::spawn_blocking(move || host.complete_context(epoch, &prepared)).await;
        }
    }
}

/// What `work` gives, or `None` when `stop` ends first; `work` is dropped then.
pub(super) async fn unless<T>(
    work: impl Future<Output = T>,
    stop: impl Future<Output = ()>,
) -> Option<T> {
    let mut work = pin!(work);
    let mut stop = pin!(stop);
    poll_fn(|cx| match work.as_mut().poll(cx) {
        Poll::Ready(done) => Poll::Ready(Some(done)),
        Poll::Pending => stop.as_mut().poll(cx).map(|()| None),
    })
    .await
}

/// Ends when the client has closed its connection and the backend's grace is over.
async fn client_left(tx: &mpsc::Sender<Result<Frame<Bytes>, Error>>) {
    tx.closed().await;
    tokio::time::sleep(CLIENT_LEFT_GRACE).await;
}

/// Passes the backend's frames on until its body ends. After a downstream drop it reads on, for as
/// long as its caller lets it ([`client_left`]). A transport error makes the permit uncertain. Used by the drain above, and by
/// nothing outside this module. Each data frame is shown to the request's count on its way, which
/// keeps the end of the body and nothing more; the result is whether the body ended cleanly.
async fn relay_frames(
    incoming: &mut Incoming,
    tx: &mpsc::Sender<Result<Frame<Bytes>, Error>>,
    permit: Option<&RequestPermit>,
    mut metered: Option<&mut Metered>,
) -> bool {
    let mut connected = true;
    while let Some(frame) = incoming.frame().await {
        let frame = frame.map_err(|error| Box::new(error) as Error);
        let ended = frame.is_err();
        if let (Some(metered), Ok(frame)) = (metered.as_deref_mut(), &frame)
            && let Some(data) = frame.data_ref()
        {
            metered.frame(data);
        }
        if ended && let Some(permit) = permit {
            permit.uncertain("backend response ended with transport error; automatic unload blocked until explicit launch");
        }
        if connected && tx.send(frame).await.is_err() {
            connected = false;
        }
        if ended {
            return false;
        }
    }
    true
}

/// The body of a relayed answer: the frames the drain task puts in, until the backend's body ends.
/// Its end also closes the drain's waiting point, so the task that keeps the permit is not left
/// standing on a channel nobody reads.
pub(super) struct ChannelBody {
    pub(super) receiver: mpsc::Receiver<Result<Frame<Bytes>, Error>>,
    pub(super) finished: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Drop for ChannelBody {
    fn drop(&mut self) {
        if let Some(tx) = self.finished.take() {
            // best effort: the receiver is gone when the response task ended first
            let _ = tx.send(());
        }
    }
}

impl Body for ChannelBody {
    type Data = Bytes;
    type Error = Error;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Error>>> {
        let result = self.receiver.poll_recv(cx);
        if matches!(result, Poll::Ready(None))
            && let Some(tx) = self.finished.take()
        {
            // best effort: the receiver is gone when the response task ended first
            let _ = tx.send(());
        }
        result
    }
}
