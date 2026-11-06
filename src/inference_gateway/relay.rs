//! The relay of a backend's answer to the client: the body the client reads, the drain that keeps
//! the request's place on the model until the backend has finished, and the frame pass-through.
//!
//! Nothing is buffered here. Every frame the backend sent reaches the client as it came, which is
//! the rule of a streamed request: `routing`'s verified path reads the one answer it can hold
//! whole, and every other answer — a stream, a body of no declared length, a refusal of the
//! backend's own — runs through [`relay_frames`] and is relayed as it arrives.
//!
//! What must not break: a client that stops reading, or walks away, does **not** release the place
//! on the model. Only the backend's upstream EOF does, which is why the drain keeps reading after
//! the downstream is gone: EOF, not a disconnected client, proves the model finished computing, so
//! no idle unload races it. A body that ends in a transport error makes that place *uncertain*
//! ([`RequestPermit::uncertain`]), which blocks an automatic unload until an explicit launch.
//!
//! Locks: none. The permit, the slot the ledger gave the request, the task driving the backend
//! connection, and the conversation the host prepared are values this module owns for the life of
//! the response. The host hook that completes
//! a conversation runs on a blocking thread, after the response ended, and its failure is not a
//! failure of an answer that was already delivered.

use super::Error;
use super::counters::Metered;
use super::forward::Completion;
use super::slots::Ticket;
use crate::hibernation::RequestPermit;
use http_body_util::BodyExt;
use hyper::body::{Body, Bytes, Frame, Incoming};
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::sync::mpsc;

/// Streams a backend response to the client and keeps the request's permit until the backend has
/// finished, whatever the client does.
pub(super) struct ResponseDrain {
    pub(super) incoming: Incoming,
    pub(super) tx: mpsc::Sender<Result<Frame<Bytes>, Error>>,
    pub(super) permit: Option<RequestPermit>,
    /// The slot this request holds. It goes back at the backend's EOF, where the proof that the
    /// model stopped computing is. The permit travels on past it — to the end of the downstream
    /// and the host's completion — so the two lifetimes are **not** the same, and the gate's
    /// serial rule is what covers the gap (M-4, R-9).
    pub(super) slot: Option<Ticket>,
    pub(super) driver: tokio::task::JoinHandle<()>,
    pub(super) finished: tokio::sync::oneshot::Receiver<()>,
    pub(super) completion: Option<Completion>,
    /// The request's count, settled at the backend's EOF: finished when the body ended cleanly,
    /// failed when it ended in a transport error (`counters`).
    pub(super) metered: Option<Metered>,
}

impl ResponseDrain {
    pub(super) async fn run(self) {
        let Self {
            incoming,
            tx,
            permit,
            slot,
            driver,
            finished,
            completion,
            mut metered,
        } = self;
        let clean = relay_frames(incoming, tx, permit.as_ref(), metered.as_mut()).await;
        // Upstream EOF: the model is done, and the slot it held is free for the next in line.
        drop(slot);
        if let Some(metered) = metered.filter(|_| clean) {
            metered.complete();
        }
        driver.abort();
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

/// Passes the backend's frames on until its body ends. On a downstream drop it keeps draining:
/// EOF, not a disconnected client, proves a backend has finished computing, so no idle unload
/// can race it. A transport error makes the permit uncertain. Used by the drain above, and by
/// nothing outside this module. Each data frame is shown to the request's count on its way, which
/// keeps the end of the body and nothing more; the result is whether the body ended cleanly.
async fn relay_frames(
    mut incoming: Incoming,
    tx: mpsc::Sender<Result<Frame<Bytes>, Error>>,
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
