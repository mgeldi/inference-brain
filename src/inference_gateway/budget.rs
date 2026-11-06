//! The bytes of request bodies the gateway holds in memory, across all its connections.
//!
//! A body is read whole before its request is admitted, so what a client has uploaded is memory the
//! gateway owns before anyone has decided to serve it, and a request that is admitted waits in the
//! queue with its body for as long as the model is busy. The size limit of one request does not
//! bound that: it takes as many connections as the cap allows to hold all of RAM. [`BodyBudget`]
//! does. A body reserves its bytes before the first of them is read, and gives them back when it
//! has left the gateway: the request was answered, refused, abandoned, or written to the backend
//! ([`Held`]). A request that finds the budget used up is turned away with a 503 and no body read.
//! The budget is not a queue: nothing waits for it.
//!
//! A body is not the whole of what one request costs. The conversation identity of a request is
//! parsed from its bytes into a tree — a node per value, a key and a map entry per member — and
//! the preparation keeps, beside it, the canonical text it hashes the identity from and the digest
//! chain that outlives the tree. That peak is **counted** from the body's own shape
//! ([`parse_cost::count`]), not estimated by a multiplier: a fixed factor of the body's bytes is
//! not an upper bound for a body of many tiny nodes. The counted peak is charged to the
//! reservation of the body it is built from ([`Reservation::allowance`], BC-13) in the three parts
//! the preparation spends it in ([`ParseRoom`]): the tree and what dies with it, the identity the
//! request's completion carries, and the identity the archive keeps live. Each part is given back
//! by its own guard ([`ParseCharge`]), at the end of the thing it pays for, on every path the
//! preparation ends by. The room is asked for **where the preparation will build the tree** — the
//! host takes it after its launch and caching decision, and a request the archive does not serve
//! is charged as the body it is (R-M3-54). No room for a peak that is to be spent means a
//! **refusal**: the request is answered the 503 of a full budget, with its body not forwarded, and
//! no tree built.

pub(crate) use self::parse_cost::{CountError, Counted};
use super::error::GatewayError;
use crate::sync::LockExt;
use hyper::body::{Body, Bytes, Frame, SizeHint};
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

/// The counted cost model of one body's parse: the allocation-free pass that reads the bytes and
/// the per-node constants that turn what it saw into bytes. It lives with the budget its numbers
/// are charged to, and is the only place a peak of a parse is stated.
pub(crate) mod parse_cost;

/// How many bytes of request bodies may be held at once, and how many of them one remote address
/// may hold. Without the share a single host that can reach the port fills the budget, by declaring
/// bodies it never sends, and turns every other client away; with it the host fills its own share
/// and no more. The clients on this machine have no share: only the whole budget bounds them.
#[derive(Debug)]
pub(super) struct BodyBudget {
    used: AtomicUsize,
    cap: usize,
    share: usize,
    /// What each remote address holds. A leaf lock, held for one addition or subtraction; an address
    /// that holds nothing is not in it.
    held: Mutex<HashMap<IpAddr, usize>>,
    /// The gate a test stands the splice's copy still by: `None` is the ordinary budget. A sender
    /// installed here is waited for on the thread that makes the copy, **after** its charge has been
    /// taken and **before** a byte of it is allocated, so a test can prove that the charge is held
    /// at the moment its client walks away (`park_the_copy`, `stand_still_before_the_copy`).
    #[cfg(all(test, unix))]
    copy_gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl BodyBudget {
    /// A budget of `cap` bytes whose addresses are held to no share but the whole.
    #[cfg(test)]
    pub(super) fn new(cap: usize) -> Arc<Self> {
        Self::with_share(cap, cap)
    }

    /// A budget of `cap` bytes, of which one remote address may hold `share`.
    pub(super) fn with_share(cap: usize, share: usize) -> Arc<Self> {
        Arc::new(Self {
            used: AtomicUsize::new(0),
            cap,
            share,
            held: Mutex::new(HashMap::new()),
            #[cfg(all(test, unix))]
            copy_gate: Mutex::new(None),
        })
    }

    /// Stands the next splice copy still on the thread that makes it, and hands back the sender
    /// that lets it go. The test that proves a charge does not outlive the request that paid for
    /// it needs the copy to be *standing*, with its bytes charged, at the moment the client leaves.
    #[cfg(all(test, unix))]
    pub(super) fn park_the_copy(&self) -> std::sync::mpsc::Sender<()> {
        let (sent, arrived) = std::sync::mpsc::channel();
        *self.copy_gate.lock_recover() = Some(arrived);
        sent
    }

    /// The copy step's own wait: no gate installed, no wait at all.
    #[cfg(all(test, unix))]
    pub(super) fn stand_still_before_the_copy(&self) {
        let parked = self.copy_gate.lock_recover().take();
        if let Some(arrived) = parked {
            // best effort: a gate the test threw away is a copy that runs at once
            let _ = arrived.recv();
        }
    }

    /// The bytes held now.
    #[cfg(test)]
    pub(super) fn in_use(&self) -> usize {
        self.used.load(Ordering::SeqCst)
    }

    /// The bytes held now by `peer`.
    #[cfg(test)]
    pub(super) fn held_by(&self, peer: IpAddr) -> usize {
        self.held.lock_recover().get(&peer).copied().unwrap_or(0)
    }

    /// How many remote addresses hold bytes now.
    #[cfg(test)]
    pub(super) fn addresses_holding(&self) -> usize {
        self.held.lock_recover().len()
    }

    /// Takes `bytes` for a body that is about to be read, or refuses without waiting.
    #[cfg(test)]
    pub(super) fn reserve(self: &Arc<Self>, bytes: usize) -> Result<Reservation, GatewayError> {
        self.reserve_for(bytes, None)
    }

    /// The same for a body of `peer`, a remote address that is held to its share, or of a client on
    /// this machine, which is `None`.
    pub(super) fn reserve_for(
        self: &Arc<Self>,
        bytes: usize,
        peer: Option<IpAddr>,
    ) -> Result<Reservation, GatewayError> {
        let mut reservation = Reservation {
            budget: Arc::clone(self),
            bytes: 0,
            peer,
        };
        reservation.cover(bytes)?;
        Ok(reservation)
    }

    /// Adds `more` to the bytes held, unless that goes over the share of `peer` or over the cap.
    /// Each check and addition is one step, so concurrent callers can never hold more than either
    /// between them; a body refused by the whole gives its address back what it took.
    ///
    /// Bytes taken here are held by nobody, which is why nothing outside this module asks for them:
    /// a caller that needs bytes for longer than the statement that asked for them — the second body
    /// of a request, the copy a splice makes — reserves a [`Reservation`] for them and hands that
    /// guard to the request ([`Reservation::adopt`], [`Self::reserve_for`]), so the bytes leave with
    /// the request that owns the guard. A raw take on a thread the request does not own is kept by
    /// the budget when that request's future dies: the leak the guard is there to prevent.
    fn take(&self, more: usize, peer: Option<IpAddr>) -> Result<(), GatewayError> {
        if let Some(peer) = peer {
            self.take_share(peer, more)?;
        }
        let taken = self
            .used
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |used| {
                used.checked_add(more).filter(|total| *total <= self.cap)
            })
            .is_ok();
        if !taken {
            if let Some(peer) = peer {
                self.give_back_share(peer, more);
            }
            return Err(GatewayError::BodyBufferFull);
        }
        Ok(())
    }

    fn take_share(&self, peer: IpAddr, more: usize) -> Result<(), GatewayError> {
        // The share keys on the same /64 as the connection caps (BC-12, `peers::peer_key`, which
        // canonicalizes a dual-stack socket's mapped address for both of them — M-11).
        let peer = super::peers::peer_key(peer);
        let mut held = self.held.lock_recover();
        let bytes = held.entry(peer).or_insert(0);
        match bytes.checked_add(more).filter(|total| *total <= self.share) {
            Some(total) => {
                *bytes = total;
                Ok(())
            }
            None => {
                if *bytes == 0 {
                    held.remove(&peer);
                }
                Err(GatewayError::BodyShareFull)
            }
        }
    }

    fn give_back_share(&self, peer: IpAddr, bytes: usize) {
        // The same key [`Self::take_share`] charged, /64 and canonicalized (`peers::peer_key`).
        let peer = super::peers::peer_key(peer);
        let mut held = self.held.lock_recover();
        if let Some(total) = held.get_mut(&peer) {
            *total = total.saturating_sub(bytes);
            if *total == 0 {
                held.remove(&peer);
            }
        }
    }

    fn give_back(&self, bytes: usize, peer: Option<IpAddr>) {
        self.used.fetch_sub(bytes, Ordering::SeqCst);
        if let Some(peer) = peer {
            self.give_back_share(peer, bytes);
        }
    }
}

/// Runs `parse` inside the room that was taken for its peak: the guard moves in with the bytes it
/// pays for, the tree is built inside the closure, and the room is given back when the closure
/// returns. This is the whole of the ordering of BC-13 in one call — the charge is taken before a
/// byte of the tree exists, the tree has no scope wider than the parse, and the room leaves with
/// it (M-1, I-3). A `None` room is a preparation that was given no room to spend, and runs the
/// parse with nothing charged.
pub(crate) fn charged<T>(room: Option<ParseCharge>, parse: impl FnOnce() -> T) -> T {
    let _room = room;
    parse()
}

/// Bytes of the budget held by one body. Dropping it gives them back, whichever way the request
/// ends. The request's own peak — the tree its body is parsed into — is charged through this
/// reservation ([`Reservation::allowance`]), against the same cap and the same share of its
/// address, on top of these bytes: a request has one place in the budget, not two.
#[derive(Debug)]
pub(super) struct Reservation {
    budget: Arc<BodyBudget>,
    bytes: usize,
    peer: Option<IpAddr>,
}

impl Reservation {
    /// Grows the reservation to `total` bytes, if it holds fewer. A body of undeclared length
    /// grows it as it arrives.
    pub(super) fn cover(&mut self, total: usize) -> Result<(), GatewayError> {
        let more = total.saturating_sub(self.bytes);
        if more == 0 {
            return Ok(());
        }
        self.budget.take(more, self.peer)?;
        self.bytes = total;
        Ok(())
    }

    /// Records the bytes of `taken` — a guard this request's own work reserved on the budget, for
    /// the second body of a splice, paid for **before** a byte of it exists — and lets this
    /// reservation hand them back, on every path the request ends by. The guard is emptied as it is
    /// taken over, so its `Drop` gives these bytes back to no one but this reservation.
    ///
    /// `taken` must be of the same budget and the same peer as this one, which is what the guard of
    /// a request's own copy is: the share of the address is moved with the bytes, not left behind.
    ///
    /// A second body pays on top of the first: `cover` of the copy's size would grow the
    /// reservation to the larger of the two bodies and charge nothing for the peak of the two, which
    /// is the memory the limit is there to bound.
    pub(super) fn adopt(&mut self, mut taken: Reservation) {
        self.bytes = self.bytes.saturating_add(taken.bytes);
        taken.bytes = 0;
    }

    /// The handle this request's parsed tree is charged to: the same budget, the same share of
    /// the address that sent the body, and the cap checked against these bytes plus the tree's.
    /// It travels into the host's preparation of the request's conversation (BC-13), where the
    /// tree is built and dropped, and the peak is handed back by the guard the charge returns
    /// ([`Allowance::tree`]). It is deliberately not a second reservation: one request has one
    /// place in the budget, the peak of a body and its tree is bounded by the one cap that
    /// already holds the body, and the share of its address moves with the bytes instead of
    /// opening a second allowance for the same client.
    pub(crate) fn allowance(&self) -> Allowance {
        Allowance {
            budget: Arc::clone(&self.budget),
            peer: self.peer,
        }
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.budget.give_back(self.bytes, self.peer);
    }
}

/// What the tree of one request's body is charged to: the handle of that request's own
/// reservation, from [`Reservation::allowance`].
#[derive(Clone, Debug)]
pub(crate) struct Allowance {
    budget: Arc<BodyBudget>,
    peer: Option<IpAddr>,
}

impl Allowance {
    /// Charges the counted peak of one preparation — the whole of [`Counted::peak`], every part of
    /// it at once — on top of the bytes this handle's reservation already holds. The cap and the
    /// share of the address are checked against the sum in one step, so a request is refused the
    /// peak it has no room for and a refusal takes nothing: no part of a refused peak stands
    /// charged, and the answer is the 503 of a full budget, not a request served without its
    /// conversation. The three guards that come back are the parts of the peak
    /// ([`Counted::parts`]), each given back at the end of the thing it pays for.
    pub(crate) fn room(&self, counted: &Counted) -> Result<ParseRoom, GatewayError> {
        let total = counted.peak();
        self.budget.take(total, self.peer)?;
        let held = ParseCharge {
            budget: Arc::clone(&self.budget),
            bytes: total,
            peer: self.peer,
        };
        Ok(held.into_parts(counted))
    }

    /// Charges `bytes` on top of the bytes this handle's reservation already holds, and hands back
    /// the one guard that gives them back. The accounting tests ask for a number they chose; the
    /// preparation of a request asks for a counted [`Counted::peak`] through [`Self::room`], which
    /// is the only way a real request is charged.
    #[cfg(test)]
    pub(crate) fn take(&self, bytes: usize) -> Result<ParseCharge, GatewayError> {
        self.budget.take(bytes, self.peer)?;
        Ok(ParseCharge {
            budget: Arc::clone(&self.budget),
            bytes,
            peer: self.peer,
        })
    }

    /// An allowance over a budget of its own, for the host-side tests of `supervisor::gateway_host`
    /// that build a request by hand with no gateway standing behind it: the peak they charge is
    /// paid on a budget that measures that request alone. Gated with the Unix test module that
    /// uses it, so the Windows test build carries no unused helper.
    #[cfg(all(test, unix))]
    pub(crate) fn unbacked() -> Self {
        Self::over(usize::MAX, usize::MAX, None)
    }

    /// The same, over a budget of `cap` bytes with a `share` for `peer`: a test of the host's
    /// refusal needs a budget that **runs out**, and needs to read what stands charged on it,
    /// without naming the gateway's budget type outside the gateway.
    #[cfg(all(test, unix))]
    pub(crate) fn over(cap: usize, share: usize, peer: Option<IpAddr>) -> Self {
        let budget = BodyBudget::with_share(cap, share);
        Self {
            peer,
            budget: Arc::clone(&budget),
        }
    }

    /// The bytes standing charged on this allowance's budget: for a test of what a preparation
    /// holds and gives back.
    #[cfg(all(test, unix))]
    pub(crate) fn held(&self) -> usize {
        self.budget.in_use()
    }
}

/// The bytes one request's parsed tree holds of the body budget, on top of the body it was built
/// from. Dropping it hands them back: this is the whole of the release rule of BC-13 — the tree is
/// charged while it lives, by the request that pays for its bytes, on every path the preparation
/// ends by. It is the only one that hands these bytes back: the reservation of the body gives back
/// its own bytes and nothing of the tree's, so the two never double-charge a budget, and a tree
/// that stands while the future of the request that asked for it is being dropped is charged for
/// exactly as long as it stands.
#[derive(Debug)]
pub(crate) struct ParseCharge {
    budget: Arc<BodyBudget>,
    bytes: usize,
    peer: Option<IpAddr>,
}

impl ParseCharge {
    /// Cuts this charge in two: `first` bytes in one guard and the rest in the other, the two
    /// summing to what was taken. The halves are the parts of one counted peak, each released by
    /// the owner of the memory it pays for; the budget is asked once, so a peak that does not fit
    /// is refused whole and charges nothing.
    pub(crate) fn split(mut self, first: usize) -> (ParseCharge, ParseCharge) {
        let bytes = self.bytes;
        let first = first.min(bytes);
        let tail = ParseCharge {
            budget: Arc::clone(&self.budget),
            bytes: bytes.saturating_sub(first),
            peer: self.peer,
        };
        self.bytes = first;
        (self, tail)
    }

    /// The three guards of one counted peak, from [`Allowance::room`]: the whole of this charge's
    /// bytes are handed to them, and the three sum to what was taken — the split cuts [`Counted::parts`]
    /// off the total in order, so the last of the three is what the first two leave behind.
    fn into_parts(self, counted: &Counted) -> ParseRoom {
        let (tree, completion, archive) = counted.parts();
        let (tree, rest) = self.split(tree);
        let (completion, archive_left) = rest.split(completion);
        debug_assert_eq!(
            archive_left.bytes, archive,
            "the parts of a counted peak sum to its total"
        );
        ParseRoom {
            tree: Some(tree),
            completion: Some(completion),
            archive: Some(archive_left),
        }
    }
}

impl Drop for ParseCharge {
    fn drop(&mut self) {
        self.budget.give_back(self.bytes, self.peer);
    }
}

/// The counted peak of one request's preparation, taken from its body's own reservation in three
/// parts, each handed back at the end of the thing it pays for:
///
/// - the tree, with the canonical text and the copies that live and die with it
///   ([`Counted::tree`], moved out by [`Self::tree`] and dropped with the parse),
/// - the identity the request's completion carries, until the response has drained
///   ([`Self::completion`]),
/// - the identity the archive keeps as its live context, until that context is replaced, retired
///   or discarded ([`Self::archive`]).
///
/// A part nobody takes is dropped with this value, which is what a preparation that never needs
/// it — no gateway conversation to prepare, a lifecycle that moved past the request, a refusal
/// before the parse — gives back at once.
#[derive(Debug)]
pub(crate) struct ParseRoom {
    tree: Option<ParseCharge>,
    completion: Option<ParseCharge>,
    archive: Option<ParseCharge>,
}

impl ParseRoom {
    /// The room for the tree, moved out once: whoever holds it holds the peak of the parse, and
    /// the tree is built inside the scope of that holder. `None` is the second asking.
    pub(crate) fn tree(&mut self) -> Option<ParseCharge> {
        self.tree.take()
    }

    /// The room for the identity the request's completion carries, moved out once.
    pub(crate) fn completion(&mut self) -> Option<ParseCharge> {
        self.completion.take()
    }

    /// The room for the identity the archive keeps live, moved out once, as the opaque drop token
    /// the archive stores: the archive owns no budget type, and the bytes leave when the live
    /// context the token pays for stops being live.
    pub(crate) fn archive(&mut self) -> Option<std::sync::Arc<dyn std::fmt::Debug + Send + Sync>> {
        self.archive
            .take()
            .map(|charge| Arc::new(charge) as Arc<dyn std::fmt::Debug + Send + Sync>)
    }
}

/// The body of the request sent to the backend. It keeps the reservation of the bytes it carries
/// until hyper drops it, which is when the last of them has been written to the backend: a request
/// that waits in the queue, and one that is being sent, both count against the budget.
pub(super) struct Held {
    body: http_body_util::Full<Bytes>,
    _reservation: Option<Reservation>,
}

impl Held {
    /// `body`, with the reservation of its bytes if it has one.
    pub(super) fn new(body: Bytes, reservation: Option<Reservation>) -> Self {
        Self {
            body: http_body_util::Full::new(body),
            _reservation: reservation,
        }
    }
}

impl Body for Held {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Pin::new(&mut self.body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv6Addr};

    #[test]
    fn a_reservation_gives_its_bytes_back_when_it_ends() {
        let budget = BodyBudget::new(100);

        let first = budget.reserve(60).unwrap();
        assert_eq!(budget.in_use(), 60);
        let second = budget.reserve(40).unwrap();
        assert_eq!(budget.in_use(), 100);
        drop(first);
        assert_eq!(budget.in_use(), 40);
        drop(second);

        assert_eq!(budget.in_use(), 0);
    }

    #[test]
    fn a_reservation_over_the_cap_is_refused_and_takes_nothing() {
        let budget = BodyBudget::new(100);
        let held = budget.reserve(60).unwrap();

        let refused = budget.reserve(41);

        assert!(matches!(refused, Err(GatewayError::BodyBufferFull)));
        assert_eq!(refused.err().map(|error| error.status()), Some(503));
        assert_eq!(budget.in_use(), 60);
        // What fits still does.
        let rest = budget.reserve(40).unwrap();
        drop((held, rest));
        assert_eq!(budget.in_use(), 0);
    }

    /// A copy of a body is charged on top of the body it was made from: the peak of the two is
    /// what the budget bounds, not the larger of the two. The charge is a reservation of its own,
    /// taken before the copy is allocated, and the request adopts that guard: a refusal of the
    /// reservation leaves the reservation as it was, and what it took leaves with the request.
    #[test]
    fn a_second_body_added_to_a_reservation_is_refused_when_the_two_do_not_fit() {
        let budget = BodyBudget::new(100);
        let mut body = budget.reserve(60).unwrap();

        // Growing to the size of the copy would ask for nothing: the copy is 60 bytes more.
        body.cover(60).unwrap();
        assert_eq!(budget.in_use(), 60);
        let refused = budget.reserve_for(60, None);

        assert!(matches!(refused, Err(GatewayError::BodyBufferFull)));
        assert_eq!(budget.in_use(), 60, "a refusal takes nothing");
        let extra = budget.reserve_for(40, None).unwrap();
        // The 40 bytes the request's own work reserved are the request's to hand back.
        body.adopt(extra);
        assert_eq!(budget.in_use(), 100);
        drop(body);
        assert_eq!(budget.in_use(), 0);
    }

    /// The charge of a second body is a guard, and a guard is RAII: adopted, its bytes leave with
    /// the reservation that took them over, the address's share of them included; dropped, it gives
    /// them back at once, which is what a request the client walked away from does with the charge
    /// of a copy that is still being made.
    #[test]
    fn an_adopted_guard_is_handed_back_by_the_reservation_that_took_it_over() {
        let budget = BodyBudget::with_share(100, 60);
        let mut body = budget.reserve_for(40, peer(1)).unwrap();
        let guard = budget.reserve_for(20, peer(1)).unwrap();

        assert_eq!(budget.in_use(), 60);
        assert_eq!(budget.held_by(IpAddr::from([10, 0, 0, 1])), 60);
        body.adopt(guard);
        assert_eq!(
            budget.in_use(),
            60,
            "the adopt moves the debt, it pays nothing twice"
        );

        drop(body);
        assert_eq!(budget.in_use(), 0);
        assert_eq!(
            budget.held_by(IpAddr::from([10, 0, 0, 1])),
            0,
            "the share of the address is given back with the bytes it holds"
        );

        // A guard nobody adopts releases itself: the copy's charge does not outlive the request
        // that asked for it.
        let body = budget.reserve_for(40, peer(2)).unwrap();
        let guard = budget.reserve_for(20, peer(2)).unwrap();
        assert_eq!(budget.held_by(IpAddr::from([10, 0, 0, 2])), 60);

        drop(guard);
        assert_eq!(budget.held_by(IpAddr::from([10, 0, 0, 2])), 40);
        assert_eq!(budget.in_use(), 40);
        drop(body);
        assert_eq!(budget.in_use(), 0);
        assert_eq!(budget.addresses_holding(), 0);
    }

    /// BC-13, in the one interleaving a request can leave the parse allowance in: the future dies
    /// at the `.await` of the host call and the guard outlives the reservation it rode. Each of
    /// the two hands back its own bytes, once, and the budget is left empty and not under-flowed.
    /// A reservation that handed back what it saw standing charged here would give the tree's
    /// bytes away twice.
    #[test]
    fn the_parse_allowance_is_handed_back_once_by_the_request_whose_future_died() {
        let budget = BodyBudget::with_share(2_000, 1_200);
        let mut body = budget.reserve_for(100, peer(1)).unwrap();

        let charge = body.allowance().take(800).unwrap();
        assert_eq!(
            budget.in_use(),
            900,
            "the body and its counted tree, as one request's peak"
        );
        body.cover(150).unwrap();
        assert_eq!(
            budget.in_use(),
            950,
            "the cap is checked against the body's bytes plus the tree's, in both directions"
        );
        assert!(
            body.cover(1_460).is_err(),
            "a body that would take the peak over the share it has is refused with the tree \
             standing"
        );

        drop(body);
        assert_eq!(
            budget.in_use(),
            800,
            "the body's bytes leave with the reservation"
        );
        drop(charge);
        assert_eq!(
            budget.in_use(),
            0,
            "and the tree's with the guard, once each"
        );
        assert_eq!(
            budget.addresses_holding(),
            0,
            "the address's share is whole again"
        );
    }

    #[test]
    fn a_reservation_that_grows_pays_for_the_difference_only_and_can_be_refused_midway() {
        let budget = BodyBudget::new(100);
        let mut body = budget.reserve(10).unwrap();

        body.cover(30).unwrap();
        body.cover(20).unwrap();
        assert_eq!(budget.in_use(), 30);
        let mut other = budget.reserve(60).unwrap();
        assert!(matches!(body.cover(41), Err(GatewayError::BodyBufferFull)));

        // The refused growth left the reservation as it was.
        assert_eq!(budget.in_use(), 90);
        other.cover(70).unwrap();
        drop((body, other));
        assert_eq!(budget.in_use(), 0);
    }

    /// Reserves and releases bodies of every size for a while, noting the most that was held.
    fn churn(budget: &Arc<BodyBudget>, peak: &AtomicUsize, worker: usize) {
        for round in 0..2_000 {
            let size = 50 + (worker * 37 + round) % 400;
            if let Ok(held) = budget.reserve(size) {
                peak.fetch_max(budget.in_use(), Ordering::SeqCst);
                drop(held);
            }
        }
    }

    fn peer(last: u8) -> Option<IpAddr> {
        Some(IpAddr::from([10, 0, 0, last]))
    }

    #[test]
    fn an_address_cannot_hold_more_than_its_share_of_the_budget() {
        let budget = BodyBudget::with_share(100, 40);

        let one = budget.reserve_for(30, peer(1)).unwrap();
        let more = budget.reserve_for(10, peer(1)).unwrap();
        let refused = budget.reserve_for(1, peer(1));

        assert!(matches!(refused, Err(GatewayError::BodyShareFull)));
        assert_eq!(refused.err().map(|error| error.status()), Some(503));
        assert_eq!(budget.held_by(IpAddr::from([10, 0, 0, 1])), 40);
        assert_eq!(
            budget.in_use(),
            40,
            "a refusal takes nothing from the whole"
        );
        // Another address has a share of its own, and the whole is still there to share.
        let other = budget.reserve_for(40, peer(2)).unwrap();
        assert_eq!(budget.in_use(), 80);
        drop((one, more, other));
        assert_eq!(budget.in_use(), 0);
        assert_eq!(
            budget.addresses_holding(),
            0,
            "an address that holds nothing is forgotten"
        );
    }

    #[test]
    fn the_whole_budget_is_still_the_limit_for_addresses_that_are_each_within_their_share() {
        let budget = BodyBudget::with_share(100, 60);
        let first = budget.reserve_for(60, peer(1)).unwrap();

        // Within its own share, over what is left of the whole: the whole refuses, and the
        // address is not charged for what it did not get.
        let second = budget.reserve_for(50, peer(2));

        assert!(matches!(second, Err(GatewayError::BodyBufferFull)));
        assert_eq!(budget.held_by(IpAddr::from([10, 0, 0, 2])), 0);
        assert_eq!(budget.addresses_holding(), 1);
        drop(first);
    }

    #[test]
    fn the_clients_of_this_machine_count_against_the_whole_budget_only() {
        let budget = BodyBudget::with_share(100, 10);

        let local = budget.reserve_for(90, None).unwrap();

        assert_eq!(budget.in_use(), 90);
        assert_eq!(budget.addresses_holding(), 0);
        drop(local);
    }

    #[test]
    fn a_body_that_grows_is_held_to_the_share_of_its_address_too() {
        let budget = BodyBudget::with_share(100, 40);
        let mut body = budget.reserve_for(10, peer(1)).unwrap();

        body.cover(40).unwrap();
        let refused = body.cover(41);

        assert!(matches!(refused, Err(GatewayError::BodyShareFull)));
        assert_eq!(budget.held_by(IpAddr::from([10, 0, 0, 1])), 40);
        drop(body);
        assert_eq!(budget.held_by(IpAddr::from([10, 0, 0, 1])), 0);
    }

    #[test]
    fn threads_that_reserve_and_release_never_hold_more_than_the_cap() {
        let budget = BodyBudget::new(1_000);
        let peak = Arc::new(AtomicUsize::new(0));
        let workers: Vec<_> = (0..8)
            .map(|worker| {
                let (budget, peak) = (Arc::clone(&budget), Arc::clone(&peak));
                std::thread::spawn(move || churn(&budget, &peak, worker))
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }

        assert!(peak.load(Ordering::SeqCst) <= 1_000);
        assert_eq!(budget.in_use(), 0);
    }

    /// The ordering of BC-13 in the one call that owns it: [`charged`] runs the parse **inside**
    /// the room that was taken for its peak, so the room stands while the tree stands and is given
    /// back when the parse returns — not when the preparation that called it does (M-1, I-3). The
    /// tree of a client's body has no wider scope in the preparation than the parse that built it.
    #[test]
    fn the_parse_runs_inside_its_room_and_the_room_leaves_with_the_parse() {
        let counted = self::parse_cost::count(
            br#"{"messages":[{"role":"user","content":"a request of some bytes"}]}"#,
            "/completion",
        )
        .expect("the body is one JSON document");
        let budget = BodyBudget::new(10_000);
        let body = budget.reserve_for(0, None).unwrap();
        let mut room = body.allowance().room(&counted).unwrap();
        assert_eq!(budget.in_use(), counted.peak());

        let tree_lives_in = std::cell::Cell::new(0usize);
        charged(room.tree(), || {
            // The parse's own scope: the tree's room is standing here, and nowhere after.
            tree_lives_in.set(budget.in_use());
        });
        assert_eq!(
            tree_lives_in.get(),
            counted.peak(),
            "the room stands while the parse runs inside it"
        );
        assert_eq!(
            budget.in_use(),
            completion_of(&counted) + archive_of(&counted),
            "the tree's room is given back when the parse returns, and the identity's two parts \
             stay with their owners"
        );
        drop(room.completion());
        assert_eq!(budget.in_use(), archive_of(&counted));
        drop(room.archive());
        assert_eq!(budget.in_use(), 0);
    }

    /// The parts of a counted peak, for the assertion above: the identity is charged per copy, and
    /// the copies are the completion's and the archive's.
    fn completion_of(counted: &self::parse_cost::Counted) -> usize {
        counted.retained()
    }
    fn archive_of(counted: &self::parse_cost::Counted) -> usize {
        counted.retained()
    }

    /// The counted peak of a body is asked for in one step and split into the three guards the
    /// preparation spends it in: the parts sum to what was taken, each is moved out once, each is
    /// handed back by its own drop, and the body's reservation is left standing under all of it.
    #[test]
    fn the_counted_room_is_taken_in_one_step_and_split_into_its_owners() {
        let counted = self::parse_cost::count(
            br#"{"messages":[{"role":"user","content":"hi"},{"role":"user","content":"ho"}]}"#,
            "/v1/chat/completions",
        )
        .expect("the body is one JSON document");
        let (tree, completion, archive) = counted.parts();
        assert_eq!(tree + completion + archive, counted.peak());

        let budget = BodyBudget::with_share(100_000, 60_000);
        let body = budget.reserve_for(100, peer(1)).unwrap();
        let mut room = body.allowance().room(&counted).unwrap();
        assert_eq!(
            budget.in_use(),
            100 + counted.peak(),
            "the body and the whole of its counted peak, on one reservation"
        );
        assert_eq!(
            budget.held_by(IpAddr::from([10, 0, 0, 1])),
            100 + counted.peak(),
            "and on the share of the address that sent it"
        );

        let tree_guard = room.tree().expect("the tree's room, once");
        assert!(room.tree().is_none(), "the tree's room is moved out once");
        let completion_guard = room.completion().expect("the completion's room, once");
        let archive_guard = room.archive().expect("the archive's room, once");

        drop(tree_guard);
        assert_eq!(budget.in_use(), 100 + completion + archive);
        drop(completion_guard);
        assert_eq!(budget.in_use(), 100 + archive);
        drop(archive_guard);
        assert_eq!(
            budget.in_use(),
            100,
            "the body's own bytes stay with the body"
        );
        drop(body);
        assert_eq!(budget.in_use(), 0);
        assert_eq!(budget.addresses_holding(), 0);
    }

    /// A room nobody takes is given back with the value: a preparation that parses nothing —
    /// the policy off, no gateway, a lifecycle that moved past the request — pays for nothing.
    #[test]
    fn a_room_that_is_never_spent_is_handed_back_with_the_room() {
        let counted = self::parse_cost::count(br#"{"messages":["one","two"]}"#, "/completion")
            .expect("the body is one JSON document");
        let budget = BodyBudget::new(10_000);
        let body = budget.reserve(10).unwrap();

        let room = body.allowance().room(&counted).unwrap();
        assert_eq!(budget.in_use(), 10 + counted.peak());

        drop(room);
        assert_eq!(budget.in_use(), 10);
    }

    /// A counted peak the share of the address will not hold is refused **whole**: no part of it
    /// stands charged, the body keeps what it had, and the answer is the 503 of a full budget the
    /// gateway already gives.
    #[test]
    fn a_counted_peak_with_no_room_is_refused_whole() {
        let counted = self::parse_cost::count(
            &format!(r#"{{"messages":[{}]}}"#, vec!["0"; 200].join(",")).into_bytes(),
            "/v1/chat/completions",
        )
        .expect("the body is one JSON document");
        let budget = BodyBudget::with_share(100_000, 1_000);
        let body = budget.reserve_for(900, peer(1)).unwrap();
        assert!(
            counted.peak() > 1_000 - 900,
            "the peak of 200 nodes does not fit the 100 bytes left to the address"
        );

        let refused = body.allowance().room(&counted);

        assert!(
            matches!(refused, Err(GatewayError::BodyShareFull)),
            "{refused:?}"
        );
        assert_eq!(
            budget.in_use(),
            900,
            "a refusal of the peak charges no part of it"
        );
        assert_eq!(budget.held_by(IpAddr::from([10, 0, 0, 1])), 900);
    }

    /// The charge is of the **shape**: two bodies of the same byte count are not two of the same
    /// peak. A long string is one node; the same bytes as `0` items are a node per two bytes.
    #[test]
    fn the_charge_follows_the_shape_and_not_the_length_of_the_body() {
        // The same bytes of body, two shapes: one string of 400, and 200 items of `0` and a comma.
        let text = format!(r#"{{"messages":"{}"}}"#, "u".repeat(399)).into_bytes();
        let items = format!(r#"{{"messages":[{}]}}"#, vec!["0"; 200].join(",")).into_bytes();
        assert_eq!(text.len(), items.len(), "the same length of body");
        let counted_text =
            self::parse_cost::count(&text, "/completion").expect("the body is one JSON document");
        let counted_items =
            self::parse_cost::count(&items, "/completion").expect("the body is one JSON document");
        assert!(
            counted_items.tree() > counted_text.tree(),
            "{} bytes of `0` items cost {} and the same bytes of text cost {}",
            items.len(),
            counted_items.tree(),
            counted_text.tree()
        );
        assert!(
            counted_text.retained() <= counted_items.retained(),
            "one digest for a string prompt, one per item of an array"
        );
    }

    #[test]
    fn a_body_for_the_backend_holds_its_reservation_until_it_is_dropped() {
        let budget = BodyBudget::new(100);
        let held = Held::new(Bytes::from_static(b"{}"), Some(budget.reserve(2).unwrap()));
        assert_eq!(held.size_hint().exact(), Some(2));
        assert_eq!(budget.in_use(), 2);

        drop(held);

        assert_eq!(budget.in_use(), 0);
    }

    /// BC-12 and BC-13 together: the counted peak of a parse is charged to the **same /64 share**
    /// as the body it is built from. The temporary addresses of one prefix fill one allowance with
    /// their bodies and their trees, and a sibling of the /64 is refused by what the first of them
    /// has standing charged — the room of a tree is not a second place a client buys.
    #[test]
    fn two_addresses_of_one_sixty_four_share_the_charge_of_a_parsed_tree() {
        let one = IpAddr::from([
            0x2001, 0x0db8, 0x1234, 0x5678, 0x0000, 0x0000, 0x0000, 0x0001,
        ]);
        let two = IpAddr::from([
            0x2001, 0x0db8, 0x1234, 0x5678, 0xdead, 0xbeef, 0xcafe, 0xf00d,
        ]);
        let body = br#"{"messages":[{"role":"user","content":"a request of some bytes here"}]}"#;
        let counted =
            self::parse_cost::count(body, "/v1/chat/completions").expect("the body is a document");
        let budget = BodyBudget::with_share(100_000, body.len() + counted.peak());

        let held = budget.reserve_for(body.len(), Some(one)).unwrap();
        let mut room = held.allowance().room(&counted).unwrap();
        let the_sixty_four = IpAddr::from([0x2001, 0x0db8, 0x1234, 0x5678, 0, 0, 0, 0]);
        assert_eq!(
            super::super::peers::peer_key(one),
            the_sixty_four,
            "the key both addresses share"
        );
        assert_eq!(
            budget.held_by(the_sixty_four),
            body.len() + counted.peak(),
            "the body and the counted peak of its parse, on the one share of the /64"
        );
        assert_eq!(budget.addresses_holding(), 1, "the /64 is one address here");

        // The sibling's body finds the share already filled by the first request's tree.
        let sibling = budget.reserve_for(1, Some(two));
        assert!(
            matches!(sibling, Err(GatewayError::BodyShareFull)),
            "{sibling:?}: the /64 has one allowance, bodies and trees together"
        );

        // The tree's room leaves with the parse, and the share with the request that paid for it.
        drop(room.tree());
        drop(room.completion());
        drop(room.archive());
        assert_eq!(budget.in_use(), body.len());
        drop(held);
        assert_eq!(budget.in_use(), 0);
        assert_eq!(budget.addresses_holding(), 0);
    }

    /// The same rule on a dual-stack socket: an IPv4-mapped `::ffff:` address of a body is keyed
    /// with the IPv4 address it maps, so the body's charge and the charge of its parsed tree land
    /// on one share (R-M3-47, M-11).
    #[test]
    fn a_mapped_address_pays_its_tree_charge_on_the_share_of_its_ipv4() {
        let mapped = IpAddr::from(Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0x0a00, 0x01));
        assert!(mapped.is_ipv6(), "the address as a socket presents it");
        let body = br#"{"messages":[{"role":"user","content":"a request of some bytes here"}]}"#;
        let counted =
            self::parse_cost::count(body, "/v1/chat/completions").expect("the body is a document");
        let budget = BodyBudget::with_share(100_000, body.len() + counted.peak());

        let held = budget.reserve_for(body.len(), Some(mapped)).unwrap();
        let room = held.allowance().room(&counted).unwrap();
        assert_eq!(
            budget.held_by(IpAddr::from([10, 0, 0, 1])),
            body.len() + counted.peak(),
            "the /64-keyed share of the mapped address is the IPv4 one it maps to"
        );
        assert_eq!(budget.addresses_holding(), 1);

        drop(room);
        drop(held);
        assert_eq!(budget.in_use(), 0);
        assert_eq!(budget.addresses_holding(), 0);
    }

    /// BC-12: the per-address share keys on the same /64 as the connection caps. The temporary
    /// addresses of one IPv6 /64 fill one share, not one share each, and the bytes held by the
    /// /64 are what the reservation hands back.
    #[test]
    fn two_addresses_of_one_sixty_four_hold_one_body_share() {
        let budget = BodyBudget::with_share(100, 40);
        let one = IpAddr::from([
            0x2001, 0x0db8, 0x1234, 0x5678, 0x0000, 0x0000, 0x0000, 0x0001,
        ]);
        let two = IpAddr::from([
            0x2001, 0x0db8, 0x1234, 0x5678, 0xdead, 0xbeef, 0xcafe, 0xf00d,
        ]);

        let first = budget.reserve_for(30, Some(one)).unwrap();
        let second = budget.reserve_for(10, Some(two)).unwrap();
        let refused = budget.reserve_for(1, Some(one));

        assert!(
            matches!(refused, Err(GatewayError::BodyShareFull)),
            "the two addresses share one /64, and the /64 fills its share"
        );
        assert_eq!(budget.in_use(), 40);
        assert_eq!(budget.addresses_holding(), 1, "the /64 is one address here");
        drop((first, second));
        assert_eq!(budget.in_use(), 0);
        assert_eq!(budget.addresses_holding(), 0);
    }
}
