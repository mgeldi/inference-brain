//! The slot ledger: how many requests one endpoint admits at once, and which slot is whose.
//!
//! The ledger is the gateway's own count (R-9), layered **above** the per-endpoint FIFO of the
//! hibernation gate and downstream of it: the gate admits a request and gives it its turn, and the
//! ledger then decides how many of those started requests may be at the model together. It is not a
//! lifecycle authority — it advances no epoch, holds no fence, and its counters are the gate's, so
//! an unload, a switch and the `uncertain` accounting see every request the ledger is holding.
//! Because it can only reduce concurrency, over-admission is impossible here: a request the ledger
//! turns away reaches the engine's own queue, which is latency, not loss.
//!
//! **The line belongs to the request that took it** (R-M3-40): a place is an RAII guard, and it
//! leaves the line — and gives back the slot it took — the moment its owner is dropped: the client
//! gone, the wait outlasted, the future dropped at any `.await`. A request that gave up is never a
//! ghost that holds the endpoint's whole line. `slot_queue` bounds the line, and a request that
//! would exceed it is refused 503 `slots_full` with `Retry-After: 1` at once; a request the ledger
//! can serve at once is never refused for the length of the line.
//!
//! **The line is entered in the gate's order** (R-M3-43, R-M3-49): a request takes its place only
//! after the gate has given it its turn — `RequestPermit::try_start` succeeded — so the ledger
//! never numbers a slot for a request the gate has not started, and the gate's serial
//! native-cache rule never waits on a place the ledger is holding back. A request that waits for a
//! slot counts as **running** in the gate: the ledger can only reduce concurrency, and the unload
//! fence and the `uncertain` accounting never under-count it. Inside the line a place stands at the
//! gate's **ticket** of its request's admission permit, which is monotonic, and a grant serves the
//! head of it: the line is kept in the gate's order, and no request waits behind one the gate
//! would have served first.
//!
//! **The ledger is epoch-ordered** (R-M3-42): it counts one launch, and a ledger is replaced only
//! by a claim of a **newer** epoch. A claim of an epoch the ledger has moved past, and a claim
//! whose permit is no longer current, ends at once the way the gate's own stale-epoch cancellation
//! ends — with [`AdmissionError::CancelledByAuthority`], the answer `RequestPermit::try_start`
//! gives, which the port writes 503 `stale_authority`. A demand of the **same** epoch that differs
//! from the ledger standing there (a row read of another preset) keeps that ledger: the first
//! demand of an epoch wins, so a held ticket and a queued place are never discarded and a running
//! stream never stops being counted.
//!
//! Capacity is the count the running launch has, as the routing view states it, capped at the
//! connections this port may hold at once ([`MAX_LEDGER_SLOTS`]). The shape of the admission is
//! the row's own derivation ([`RoutingModel::slot_admission`], R-9, R-M3-41, D-059):
//!
//! - [`SlotAdmission::Pinned`] — the backend declares `pin: true` (llama.cpp) **and** the launch
//!   states two slots or more: the ledger hands out slot numbers. A request whose `id_slot` is an
//!   integer in `0..count` takes **that** slot; one that writes `-1`, `null` or nothing takes the
//!   lowest free one and has the number written into its body; one that writes any other value —
//!   a negative that is not `-1` included — is **foreign**: the port names no slot and its body is
//!   left as the client wrote it, for the engine to answer as it answers a name it does not serve
//!   (R-M3-44). A slot a live stream holds is a queue: the request that named it waits for it, in
//!   order, ahead of the ones behind it.
//! - [`SlotAdmission::Count`] — a count to admit by, on an engine that places its own requests:
//!   which includes a pin-capable launch that **states** no count and one that states one slot.
//!   Admitted by number, and its bodies are never rewritten.
//! - [`SlotAdmission::Emulated`] — a pooled launch (the catalog's pool token and two slots or
//!   more): its slots are not equal, so the gateway's named quota ([`EMULATED_QUOTA_SLOTS`]) stands
//!   in for them. The row says `emulated`, the event log says so once per launch, a client's
//!   `id_slot` names nothing to the ledger, and no body is rewritten.
//! - [`SlotAdmission::Unbounded`] — the launch names no count: the ledger opens no count at all and
//!   admits every request, which is what the port did before it existed.
//!
//! A ticket is released at the backend's **upstream EOF**: not when the client stops reading, and
//! not at the end of a streamed answer's downstream, where the request's permit outlives the place
//! and the gate's serial rule covers the gap (M-4). A request refused by the gate, cancelled by the
//! lifecycle, or dropped by its client on the way gives its place back when its guard drops.
//!
//! Locks: the `ledger` map is a leaf of the gateway, taken for one statement and never across an
//! `.await`, a host call, disk or network; it takes no other lock, and a place's release takes the
//! same leaf for one statement. The gate is touched only through the permit a claim carries:
//! [`RequestPermit::is_current`] is one leaf read of the gate's `State` at each round of the wait,
//! taken for the statement and never held, and nothing else of the gate is read here. Nothing is
//! held while the Supervisor lock is taken.

use super::error::GatewayError;
use super::limits::Limits;
use super::limits::MAX_CONNECTIONS;
use super::notices::Notices;
use crate::hibernation::{AdmissionError, RequestPermit};
use crate::protocol::routing::{RoutingModel, SlotAdmission};
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventSeverity};
use crate::units::Port;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The gateway's quota for a **pooled** launch, standing in for slots that are not equal (D-059,
/// R-9): a pool shares its context, so one request may hold what another leaves and the slots are
/// not the same room. The count the launch states is the ceiling; this is the number of streams
/// the port admits at once beneath it, and it is what the row marks `emulated` and the event log
/// names. Documented in `docs/configuration.md` (worker pools) and `docs/control-api.md`.
pub(crate) const EMULATED_QUOTA_SLOTS: u32 = 4;

/// The most places one ledger numbers: the connections this port may hold at once
/// (`limits::MAX_CONNECTIONS`). A ledger allocates a place for every slot it names, and a catalog
/// that states a count in the billions must not become gigabytes of the gateway's memory (M-7):
/// a request that cannot be held as a connection cannot be run at this port either, so a count
/// above it is no place to wait for. Documented in `docs/control-api.md` (parallel streams).
const MAX_LEDGER_SLOTS: usize = MAX_CONNECTIONS;

/// What the client's body said of a slot, read once at the edge by the routing's scan
/// (R-M3-44). Only a **pinned** launch acts on it, and only a number it has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SlotPin {
    /// The body named no slot: no `id_slot`, a `null`, or a `-1`, which is the client's word for
    /// "you choose". On a pinned launch the ledger takes the lowest free slot and writes its
    /// number into the body.
    #[default]
    Unnamed,
    /// An integer the client wrote: on a pinned launch it names that slot, and the body is the
    /// client's own, pin and all.
    Named(u32),
    /// A number the launch has no slot for — any negative that is not `-1` included — or a value
    /// that is not an integer at all: the gateway names no slot and rewrites nothing, and the
    /// engine answers the request as it answers a name it does not serve (R-M3-44). On a launch
    /// that counts, every `id_slot` is this: the number means nothing to that engine.
    Foreign,
}

impl SlotPin {
    /// The slot the client named, and only a name of its own: `-1`, `null`, an absent key and a
    /// value the launch has none of name no slot to the ledger.
    fn named(self) -> Option<u32> {
        match self {
            Self::Named(slot) => Some(slot),
            Self::Unnamed | Self::Foreign => None,
        }
    }

    /// Whether the client asked the port to choose: `Unnamed`, the one shape whose slot the port
    /// writes into the body of a pinned launch.
    fn unnamed(self) -> bool {
        self == Self::Unnamed
    }
}

/// What one admitted request asks of the ledger: the shape its row derives, the capacity that
/// shape states, and what the client's body said of a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Demand {
    admission: SlotAdmission,
    capacity: Option<u32>,
    slot: SlotPin,
}

impl Demand {
    /// The demand of a request the ledger puts no limit on: a route with no row to read a shape
    /// from, and a launch that names no count, are the same ask.
    pub(super) const fn unbounded() -> Self {
        Self {
            admission: SlotAdmission::Unbounded,
            capacity: None,
            slot: SlotPin::Unnamed,
        }
    }

    /// The demand of the request routed to `model`, whose body said `slot` of a slot. A pool is
    /// capped by the gateway's quota, never by the launch's count alone; a pinned launch is
    /// numbered by the count it **states**, because that is the number of places the engine was
    /// told to build; a launch that counts, states or defaults, is admitted by the number it runs
    /// at, and a launch that names nothing asks for no limit (R-M3-41).
    pub(super) fn of(model: &RoutingModel, slot: SlotPin) -> Self {
        let admission = model.slot_admission();
        let stated = model.parallel_slots.filter(|slots| *slots > 0);
        let running = model.effective_slots.filter(|slots| *slots > 0);
        let capacity = match admission {
            SlotAdmission::Emulated => running
                .map(|slots| slots.min(EMULATED_QUOTA_SLOTS))
                .or(Some(EMULATED_QUOTA_SLOTS)),
            SlotAdmission::Pinned => stated,
            SlotAdmission::Count => running,
            SlotAdmission::Unbounded => None,
        };
        Self {
            admission,
            capacity,
            slot,
        }
    }

    /// The one event row of a launch's ledger: what the port admits, and in whose words. An
    /// emulated quota says so, because the number is the gateway's and not the engine's (D-059).
    /// A launch that names no count opens no ledger, so its arm is never written: the match stays
    /// total over the shape the row derives (M-1d).
    fn announced(&self, public: Port) -> String {
        let slots = self.capacity.unwrap_or(0);
        match self.admission {
            SlotAdmission::Emulated => format!(
                "public inference port {public} admits {slots} streams at once: its slots are not \
                 equal, so the gateway's quota of {slots} stands in (emulated)"
            ),
            SlotAdmission::Pinned => format!(
                "public inference port {public} admits {slots} streams at once, one per slot, and \
                  pins `id_slot`"
            ),
            SlotAdmission::Count => format!(
                "public inference port {public} admits {slots} streams at once by count: the \
                 engine places its own requests"
            ),
            SlotAdmission::Unbounded => format!(
                "public inference port {public} names no slot count, so the port admits every \
                 stream (unbounded)"
            ),
        }
    }
}

/// One endpoint's ledger of one launch: the places that are free, and the line in front of them.
struct Ledger {
    /// The launch epoch this ledger counts for. A place of an older launch gives back nothing of
    /// the new one, and a claim of an epoch this ledger has moved past ends at once (R-M3-42).
    epoch: u64,
    admission: SlotAdmission,
    capacity: usize,
    /// The line in front of the places, in the order of the **gate's tickets** (R-M3-43, R-M3-49):
    /// the line is entered after the gate's turn and kept at the ticket's order, so a grant never
    /// runs ahead of a request the gate would serve first.
    queue: VecDeque<Waiting>,
    /// The ticket holding each place, `None` while the place is free.
    held: Vec<Option<u64>>,
    /// Whether this launch's ledger has already said in the event log that a body reached it that
    /// the port could not write its slot number into (m5). The shape is the launch's and the
    /// client's to choose, so the row is said **once per launch**: the ledger's own
    /// `gateway_slots_admitted` row is one per launch for the same reason, and no client of a
    /// pinned launch can fill the log with a warning per request.
    unrewritable_said: bool,
}

/// A request waiting in the line: the gate's ticket it stands at, and the slot its body named.
struct Waiting {
    ticket: u64,
    pin: Option<usize>,
}

impl Ledger {
    fn new(epoch: u64, demand: &Demand, capacity: usize) -> Self {
        Self {
            epoch,
            admission: demand.admission,
            capacity,
            queue: VecDeque::new(),
            held: vec![None; capacity],
            unrewritable_said: false,
        }
    }

    /// Takes this request's place in the line, at the gate's order, and refuses it when the line
    /// has room for no more and no place stands free for it (R-M3-40). The bound is the line's, and
    /// the one request it never refuses is the one it serves at once: a place stands free and no
    /// other place stands in the line ahead of it (m1).
    fn enter(&mut self, at: &Claim) -> Result<(), GatewayError> {
        let place = Waiting {
            ticket: at.ticket,
            pin: self.number(&at.demand),
        };
        let at_once = self.queue.is_empty() && self.free_for(&place).is_some();
        if self.queue.len() >= at.limits.slot_queue && !at_once {
            return Err(GatewayError::SlotsFull {
                slots: self.capacity,
            });
        }
        let ahead = self
            .queue
            .iter()
            .take_while(|waiting| waiting.ticket < at.ticket)
            .count();
        self.queue.insert(ahead, place);
        Ok(())
    }

    /// The slot a request's body named, for a launch the port may number: only a **pinned** launch
    /// honours a client's `id_slot` as a pin, and only a number the launch has. A count launch and
    /// a quota have no named places for a client's number to mean, and a number out of the count
    /// is the engine's to answer, not the ledger's (R-M3-44).
    fn number(&self, demand: &Demand) -> Option<usize> {
        (self.admission == SlotAdmission::Pinned)
            .then(|| demand.slot.named())
            .flatten()
            .and_then(|slot| usize::try_from(slot).ok())
            .filter(|place| *place < self.capacity)
    }

    /// The next place in the line takes one when it is at the front and a place it can take is
    /// free. A pinned place at the front whose slot is busy holds the line: the queue is served in
    /// order, and nothing jumps ahead of the request that is waiting for its own slot.
    fn grant(&mut self, ticket: u64) -> Option<usize> {
        let place = self.queue.front()?;
        if place.ticket != ticket {
            return None;
        }
        let slot = self.free_for(place)?;
        self.held[slot] = Some(ticket);
        self.queue.pop_front();
        Some(slot)
    }

    /// The place `waiting` may take now: the one it named, when it is free, and the lowest free
    /// one when it named none.
    fn free_for(&self, waiting: &Waiting) -> Option<usize> {
        match waiting.pin {
            Some(slot) => (self.held[slot].is_none()).then_some(slot),
            None => (0..self.capacity).find(|index| self.held[*index].is_none()),
        }
    }

    /// Says, the first time only, that a body of this launch reached the port that cannot carry
    /// the slot number it chose (m5). The shape is the launch's to be told about, and a client of
    /// a pinned launch can send bodies of that shape as fast as it likes: one row per request is a
    /// log that client fills, and one row per launch is the fact an operator reads.
    fn note_unrewritable(&mut self) -> bool {
        !std::mem::replace(&mut self.unrewritable_said, true)
    }

    /// Gives back a place and a slot: the ticket of a request that ended, was refused, or was
    /// never granted its place at all.
    fn leave(&mut self, ticket: u64) {
        self.queue.retain(|waiting| waiting.ticket != ticket);
        for slot in &mut self.held {
            if *slot == Some(ticket) {
                *slot = None;
            }
        }
    }
}

/// The claim of one admitted request: its endpoint, the launch it is admitted under, the gate's
/// ticket that orders its place in the line, what its row says of its slots, and the bounds of the
/// gateway it arrived at.
#[derive(Clone, Copy, Debug)]
pub(super) struct Claim {
    pub(super) public: Port,
    pub(super) epoch: u64,
    /// The hibernation gate's ticket of the request's admission permit: the number that orders
    /// this ledger's line. The claim follows the gate's turn (R-M3-49), so the requests in the line
    /// are exactly the ones the gate has started, numbered in the gate's order (R-M3-43).
    pub(super) ticket: u64,
    pub(super) demand: Demand,
    pub(super) limits: Limits,
}

/// A place a request **owns** in the line of its endpoint (R-M3-40): it leaves the line, and gives
/// back the place it took, the moment it drops. `Slots::claim` holds it across the wait, so a
/// client that went away, a wait that ran out, and a future dropped at any `.await` — which is
/// what hyper does to the service future on a client EOF — every one of them gives the line back,
/// and the next place in it is granted. A granted place rides on in the [`Ticket`] of the request,
/// and comes back the same way.
struct Place {
    slots: Arc<Slots>,
    public: Port,
    epoch: u64,
    ticket: u64,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.slots.leave(self.public, self.epoch, self.ticket);
    }
}

/// The place of one admitted request, won: the guard that gives it back, and the slot number the
/// routing writes into the request's body. It drops at the end of the request's answer **at the
/// backend** — the upstream EOF of the relay, not the client's last read, and not the permit of a
/// streamed answer, which outlives the stream to the end of the downstream (M-4).
pub(super) struct Ticket {
    /// The place this request owns in its endpoint's line: its drop is the rule the ticket exists
    /// to keep (R-M3-40), and its endpoint and epoch are what the port's once-per-launch words
    /// are said for (m5).
    place: Place,
    /// The `id_slot` to write into the body: a slot the ledger chose for a request that named
    /// none, on a launch that can be told which slot to take (R-M3-44). `None` is the client's own
    /// body: a request that named its slot, a value the launch has none of, an engine that places
    /// its own requests, and a quota that names no places at all.
    splice: Option<u32>,
}

impl Ticket {
    /// The slot number the routing splices into the request's body, `None` when the body is the
    /// client's own.
    pub(super) fn splice(&self) -> Option<u32> {
        self.splice
    }

    /// The endpoint and the launch this ticket's place belongs to: the ledger of **that** launch
    /// is the one that has the word to say about a body it cannot write a slot number into (m5).
    fn at(&self) -> (Port, u64) {
        (self.place.public, self.place.epoch)
    }
}

/// The ledger of every endpoint this gateway serves, and the places it has handed out.
pub(super) struct Slots {
    ledger: Mutex<HashMap<Port, Ledger>>,
}

/// What asking for the ledger of a launch found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opening {
    /// This claim opens the ledger: the first of its launch, whose words the event log says once.
    Fresh,
    /// The ledger of this launch stands, with the shape and the capacity of the **first** demand
    /// of the epoch (R-M3-42): a later demand of the same epoch that reads another row changes
    /// nothing, so the tickets it holds and the places queued in it are never discarded.
    Kept,
    /// The ledger of this endpoint counts a **newer** launch, and this claim is of a generation
    /// that is gone.
    Stale,
}

/// The number of places a ledger allocates for the count a launch names (M-7): the count, capped
/// at the connections this port may hold at once, so no catalog number can grow the gateway's
/// memory past the requests it could ever run.
fn bounded(count: u32) -> usize {
    usize::try_from(count)
        .unwrap_or(MAX_LEDGER_SLOTS)
        .min(MAX_LEDGER_SLOTS)
}

/// The end of a claim the launch has moved past: the gate's own stale-epoch cancellation, the same
/// answer [`RequestPermit::try_start`] gives a ticket whose epoch is gone, which the port writes
/// 503 `stale_authority` (R-M3-42). The place a claim took is given back by its guard on the way
/// out, so an ended wait leaves the line moving.
fn stale_authority() -> GatewayError {
    GatewayError::Admission(AdmissionError::CancelledByAuthority)
}

/// The place one request won at the head of its line: the slot it came with, and the **ledger's**
/// shape. A `Kept` ledger of the standing epoch numbers the places it was opened with (R-M3-42),
/// and it is that shape — not the row this request happened to read — that decides whether a slot
/// number rides the body: the splice and the queueing follow one ledger, never two (m2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Won {
    slot: usize,
    admission: SlotAdmission,
}

impl Place {
    /// The won place: the guard carries on as the request's ticket, and the slot it names rides
    /// the body the routing writes, on a launch the **ledger** numbers and for a request that named
    /// no slot of its own (R-M3-44, m2).
    fn into_ticket(self, at: &Claim, won: Won) -> Ticket {
        let splice = (won.admission == SlotAdmission::Pinned && at.demand.slot.unnamed())
            .then_some(u32::try_from(won.slot).unwrap_or(u32::MAX));
        Ticket {
            place: self,
            splice,
        }
    }
}

impl Slots {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            ledger: Mutex::new(HashMap::new()),
        })
    }

    /// The place of one request that has **its gate turn** in the ledger of its endpoint, and the
    /// slot it came with (R-M3-49): the caller asks the gate for its turn first, so a request the
    /// gate has not started never numbers a place here. `Ok(None)` is a launch the ledger puts no
    /// limit on. A request that must wait for its place waits here, counted as running by the gate
    /// and holding its ticket, and **gives its place back the moment this future is dropped**
    /// (R-M3-40): a line that is full is [`GatewayError::SlotsFull`], a wait outlasted is the
    /// queue's own 504, and a claim the launch has moved past, or a permit the lifecycle has ended,
    /// is the gate's cancellation at once (R-M3-42).
    pub(super) async fn claim(
        self: &Arc<Self>,
        at: &Claim,
        permit: &RequestPermit,
        notices: &Notices,
    ) -> Result<Option<Ticket>, GatewayError> {
        // The gate's word first, before any ledger is opened: a claim of a launch that is gone
        // would announce a ledger nobody runs (m4).
        if !permit.is_current() {
            return Err(stale_authority());
        }
        let Some(place) = self.enter(at, notices)? else {
            return Ok(None);
        };
        let waiting = Instant::now();
        loop {
            if !permit.is_current() {
                return Err(stale_authority());
            }
            if let Some(won) = self.grant(at.public, at.epoch, place.ticket) {
                return Ok(Some(place.into_ticket(at, won)));
            }
            if waiting.elapsed() > at.limits.queue_timeout {
                return Err(GatewayError::QueueTimedOut);
            }
            tokio::time::sleep(at.limits.poll_interval).await;
        }
    }

    /// Takes the place, and announces the ledger of a launch once: the row of the event log that
    /// states what this endpoint admits, and in whose words (D-059 marks an emulated quota).
    fn enter(
        self: &Arc<Self>,
        at: &Claim,
        notices: &Notices,
    ) -> Result<Option<Place>, GatewayError> {
        let Some(count) = at.demand.capacity else {
            // A launch that names no count gives the ledger nothing to count, so it opens nothing
            // and writes no row: a capacity that was never stated is not announced (M-1d).
            return Ok(None);
        };
        let opened = self.open(at, bounded(count))?;
        if opened == Opening::Stale {
            return Err(stale_authority());
        }
        if opened == Opening::Fresh {
            notices.record(
                EventKind::GatewaySlotsAdmitted,
                EventSeverity::Info,
                at.demand.announced(at.public),
            );
        }
        Ok(Some(Place {
            slots: Arc::clone(self),
            public: at.public,
            epoch: at.epoch,
            ticket: at.ticket,
        }))
    }

    /// Opens the ledger of the launch `at` asks about and takes its place in the line, in one leaf
    /// read. A ledger is replaced only by a claim of a **newer** epoch; a claim of an older one is
    /// stale, and a demand of the epoch that stands keeps the shape, the capacity, the tickets and
    /// the places of the first demand of that epoch (R-M3-42).
    fn open(&self, at: &Claim, capacity: usize) -> Result<Opening, GatewayError> {
        let mut ledgers = self.ledger.lock_recover();
        let fresh = match ledgers.entry(at.public) {
            Entry::Vacant(empty) => {
                empty.insert(Ledger::new(at.epoch, &at.demand, capacity));
                true
            }
            Entry::Occupied(mut running) => {
                if running.get().epoch > at.epoch {
                    return Ok(Opening::Stale);
                }
                if running.get().epoch < at.epoch {
                    *running.get_mut() = Ledger::new(at.epoch, &at.demand, capacity);
                    true
                } else {
                    false
                }
            }
        };
        let Some(ledger) = ledgers.get_mut(&at.public) else {
            return Ok(Opening::Stale);
        };
        ledger.enter(at)?;
        Ok(if fresh { Opening::Fresh } else { Opening::Kept })
    }

    fn grant(&self, public: Port, epoch: u64, ticket: u64) -> Option<Won> {
        let mut ledgers = self.ledger.lock_recover();
        let ledger = ledgers.get_mut(&public)?;
        if ledger.epoch != epoch {
            return None;
        }
        let slot = ledger.grant(ticket)?;
        Some(Won {
            slot,
            admission: ledger.admission,
        })
    }

    fn leave(&self, public: Port, epoch: u64, ticket: u64) {
        if let Some(ledger) = self.ledger.lock_recover().get_mut(&public)
            && ledger.epoch == epoch
        {
            ledger.leave(ticket);
        }
    }

    /// The port's word that a body of **this launch** reached it that carries no place for the
    /// slot number it chose: the first such body of a launch says so in the event log, and every
    /// later one of the same launch is silent (m5). A client of a pinned launch may send bodies
    /// this port cannot write into as fast as it likes, and a log whose rows are one per request
    /// is a log that client fills; the number of launches bounds the rows.
    pub(super) fn note_unrewritable(&self, ticket: &Ticket) -> bool {
        let (public, epoch) = ticket.at();
        let mut ledgers = self.ledger.lock_recover();
        let Some(ledger) = ledgers.get_mut(&public) else {
            return false;
        };
        if ledger.epoch != epoch {
            // A launch the ledger has moved past says nothing: the row belongs to the launch that
            // runs, and the request that carries the loss was admitted under a gone generation.
            return false;
        }
        ledger.note_unrewritable()
    }

    /// The slots this endpoint's ledger is holding, for the tests that read a pin's place.
    #[cfg(all(test, unix))]
    pub(super) fn taken(&self, public: Port) -> Vec<usize> {
        self.ledger
            .lock_recover()
            .get(&public)
            .map(|ledger| {
                ledger
                    .held
                    .iter()
                    .enumerate()
                    .filter(|(_slot, ticket)| ticket.is_some())
                    .map(|(slot, _)| slot)
                    .collect()
            })
            .unwrap_or_default()
    }

    #[cfg(all(test, unix))]
    pub(super) fn running(&self, public: Port) -> usize {
        self.taken(public).len()
    }

    #[cfg(all(test, unix))]
    pub(super) fn waiting(&self, public: Port) -> usize {
        self.ledger
            .lock_recover()
            .get(&public)
            .map_or(0, |ledger| ledger.queue.len())
    }

    #[cfg(all(test, unix))]
    pub(super) fn capacity(&self, public: Port) -> Option<usize> {
        self.ledger
            .lock_recover()
            .get(&public)
            .map(|ledger| ledger.capacity)
    }

    /// The line this endpoint's ledger is holding, in the order it grants from, for the test that
    /// reads the gate's ticket in it (R-M3-43).
    #[cfg(all(test, unix))]
    pub(super) fn line(&self, public: Port) -> Vec<u64> {
        self.ledger
            .lock_recover()
            .get(&public)
            .map(|ledger| ledger.queue.iter().map(|waiting| waiting.ticket).collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One endpoint, for a ledger of one port.
    fn port() -> Port {
        Port::from(8081)
    }

    /// The demand of a request with a shape, a count, and what its body said of a slot.
    fn demand(admission: SlotAdmission, capacity: u32, slot: SlotPin) -> Demand {
        Demand {
            admission,
            capacity: Some(capacity),
            slot,
        }
    }

    /// The claim of a request of one launch, standing at the gate's `ticket`.
    fn claim(
        epoch: u64,
        ticket: u64,
        admission: SlotAdmission,
        capacity: u32,
        slot: SlotPin,
    ) -> Claim {
        Claim {
            public: port(),
            epoch,
            ticket,
            demand: demand(admission, capacity, slot),
            limits: Limits::DEFAULT,
        }
    }

    /// The claim of a request of a gateway whose line is bounded to `slot_queue` places.
    fn claim_at(
        slot_queue: usize,
        ticket: u64,
        admission: SlotAdmission,
        capacity: u32,
        slot: SlotPin,
    ) -> Claim {
        Claim {
            limits: Limits {
                slot_queue,
                ..Limits::DEFAULT
            },
            ..claim(1, ticket, admission, capacity, slot)
        }
    }

    fn ledger(epoch: u64, admission: SlotAdmission, capacity: u32) -> Ledger {
        Ledger::new(
            epoch,
            &demand(admission, capacity, SlotPin::Unnamed),
            bounded(capacity),
        )
    }

    /// R-M3-43: the line is ordered by the **gate's ticket**, so two places that arrive in the
    /// reverse of the gate's order are granted in the gate's order, and neither stalls under the
    /// serial native-cache rule.
    #[test]
    fn the_line_is_ordered_by_the_gate_ticket() {
        let mut line = ledger(1, SlotAdmission::Count, 1);
        let late = claim(1, 9, SlotAdmission::Count, 1, SlotPin::Unnamed);
        let early = claim(1, 4, SlotAdmission::Count, 1, SlotPin::Unnamed);
        line.enter(&late).expect("the first place to enter");
        line.enter(&early).expect("the second place to enter");
        assert_eq!(
            line.queue.iter().map(|w| w.ticket).collect::<Vec<_>>(),
            vec![4, 9],
            "the place that came later at the gate stands behind the earlier one"
        );
        assert_eq!(
            line.grant(9),
            None,
            "the later gate ticket takes nothing ahead of the earlier"
        );
        assert_eq!(line.grant(4), Some(0), "the gate's first is served first");
        assert_eq!(
            line.grant(9),
            None,
            "the one place is held by the request that runs"
        );
        line.leave(4);
        assert_eq!(
            line.grant(9),
            Some(0),
            "and the next of the gate's order is served the moment the place is free"
        );
    }

    /// R-M3-44: only a **pinned** launch is numbered by a client's `id_slot`, and only a number it
    /// has. A count launch, a quota, a number out of the count, and a value that named no number
    /// all take the lowest free place.
    #[test]
    fn only_a_pinned_launch_is_numbered_by_a_clients_slot() {
        for (admission, slot, expected) in [
            (SlotAdmission::Pinned, SlotPin::Named(2), Some(2)),
            (SlotAdmission::Pinned, SlotPin::Named(4), None),
            (SlotAdmission::Pinned, SlotPin::Named(0), Some(0)),
            (SlotAdmission::Pinned, SlotPin::Unnamed, None),
            (SlotAdmission::Pinned, SlotPin::Foreign, None),
            (SlotAdmission::Count, SlotPin::Named(2), None),
            (SlotAdmission::Emulated, SlotPin::Named(2), None),
            (SlotAdmission::Unbounded, SlotPin::Named(1), None),
        ] {
            let line = ledger(1, admission, 3);
            assert_eq!(
                line.number(&demand(admission, 3, slot)),
                expected,
                "{admission:?} of a {slot:?}"
            );
        }
    }

    /// R-M3-40: a place that leaves gives back the slot it took, and the line moves for the place
    /// behind it. A granted place leaves the queue with the grant, so a request that ends without
    /// ever being granted leaves nothing standing at the front of the line.
    #[test]
    fn a_place_that_leaves_frees_the_slot_it_took() {
        let mut line = ledger(1, SlotAdmission::Pinned, 1);
        let at = claim(1, 7, SlotAdmission::Pinned, 1, SlotPin::Named(0));
        line.enter(&at).expect("the place is taken");
        assert_eq!(line.grant(7), Some(0), "the pin names the one place");
        assert_eq!(line.held[0], Some(7), "and the place is held by its ticket");
        line.leave(7);
        assert!(
            line.queue.is_empty() && line.held.iter().all(Option::is_none),
            "leaving gives back the slot and the place"
        );
        let next = claim(1, 8, SlotAdmission::Pinned, 1, SlotPin::Unnamed);
        line.enter(&next).expect("the next place");
        assert_eq!(line.grant(8), Some(0), "the line moved on");
    }

    /// R-M3-40, the bound: a full line refuses at once a request it has no free place for, with the
    /// capacity of the ledger named. The bound is a **hard** bound (m1): the one request it never
    /// refuses is the one it serves at once — a place free with nobody standing ahead of it — and a
    /// place that comes free behind a full line is the head of that line's, never a newcomer's.
    #[test]
    fn a_line_at_its_bound_refuses_a_request_it_cannot_serve() {
        let mut line = ledger(1, SlotAdmission::Count, 1);
        let first = claim(1, 2, SlotAdmission::Count, 1, SlotPin::Unnamed);
        line.enter(&first).expect("the first place");
        assert_eq!(line.grant(2), Some(0), "the launch's one place is running");
        let bound = u64::try_from(Limits::DEFAULT.slot_queue).unwrap_or(64);
        for ticket in 3..=bound + 2 {
            let at = claim(1, ticket, SlotAdmission::Count, 1, SlotPin::Unnamed);
            line.enter(&at)
                .expect("a place within the line's bound is taken");
        }
        let over = claim(1, 100, SlotAdmission::Count, 1, SlotPin::Unnamed);
        let refused = line.enter(&over);
        assert!(
            matches!(refused, Err(GatewayError::SlotsFull { slots: 1 })),
            "the line has no room for a 65th place: {refused:?}"
        );
        line.leave(2);
        let behind = claim(1, 101, SlotAdmission::Count, 1, SlotPin::Unnamed);
        let refused = line.enter(&behind);
        assert!(
            matches!(refused, Err(GatewayError::SlotsFull { slots: 1 })),
            "the freed place belongs to the head of a line of 64, not to the 65th: {refused:?}"
        );
        assert_eq!(
            line.grant(3),
            Some(0),
            "and the head of the line is served the place that came free"
        );
        assert!(
            line.enter(&behind).is_ok(),
            "with room in the line, the newcomer takes its place behind the rest"
        );
    }

    /// R-M3-40 and m1: the bound never refuses a request the ledger serves **at once**: with the
    /// line empty and a place free, a bound of zero is no refusal.
    #[test]
    fn a_request_the_ledger_serves_at_once_is_never_refused_for_the_length_of_the_line() {
        let mut line = ledger(1, SlotAdmission::Count, 1);
        let at_once = claim_at(0, 4, SlotAdmission::Count, 1, SlotPin::Unnamed);
        line.enter(&at_once)
            .expect("an empty line with a free place is entered at a bound of zero");
        assert_eq!(line.grant(4), Some(0), "and it is served at once");
        let behind = claim_at(0, 5, SlotAdmission::Count, 1, SlotPin::Unnamed);
        let refused = line.enter(&behind);
        assert!(
            matches!(refused, Err(GatewayError::SlotsFull { slots: 1 })),
            "the bound is reached as soon as the request is not served at once: {refused:?}"
        );
    }

    /// The event log of one gateway, for the words a ledger says.
    fn notices() -> Notices {
        use crate::telemetry::EventLog;
        Notices::new(Arc::new(Mutex::new(EventLog::new(100))))
    }

    /// The ticket of a request of one launch, placed in its ledger and granted its place: for the
    /// words the ledger says about a body it cannot write a number into.
    fn ticket_of(slots: &Arc<Slots>, notices: &Notices, epoch: u64, ticket: u64) -> Ticket {
        let at = claim(epoch, ticket, SlotAdmission::Pinned, 2, SlotPin::Unnamed);
        let place = slots
            .enter(&at, notices)
            .expect("the place is taken")
            .expect("a pinned ledger is a limit to take a place in");
        let won = slots
            .grant(port(), epoch, ticket)
            .expect("the head of the line is granted a place");
        place.into_ticket(&at, won)
    }

    /// m5: the ledger of a launch says the unrewritable body **once** for that launch, and a newer
    /// launch opens the word again: the shape is the launch's to be told about, and no client of a
    /// pinned launch can fill the event log with one row per request.
    #[test]
    fn the_unrewritable_word_is_said_once_per_launch() {
        let slots = Slots::new();
        let notices = notices();
        let first = ticket_of(&slots, &notices, 3, 1);
        assert!(
            slots.note_unrewritable(&first),
            "the first body of the launch says it"
        );
        let again = ticket_of(&slots, &notices, 3, 2);
        assert!(
            !slots.note_unrewritable(&again),
            "and the launch says it no more, however many bodies of the shape arrive"
        );
        let moved = ticket_of(&slots, &notices, 4, 3);
        assert!(
            slots.note_unrewritable(&moved),
            "a newer launch opens the word again"
        );
    }

    /// m2: the splice follows the **ledger** that stands, not the row a later request read: on a
    /// `Kept` ledger of the standing epoch, a `Pinned` demand of another preset is numbered by the
    /// ledger's shape, and a `Count` ledger writes no number into any body.
    #[test]
    fn the_splice_follows_the_ledger_that_stands() {
        let slots = Slots::new();
        let notices = notices();
        let count = claim(1, 1, SlotAdmission::Count, 2, SlotPin::Unnamed);
        assert_eq!(
            slots.open(&count, 2).expect("the ledger opens"),
            Opening::Fresh,
            "the launch's first demand sets the shape"
        );
        assert_eq!(
            slots.grant(port(), 1, 1),
            Some(Won {
                slot: 0,
                admission: SlotAdmission::Count,
            }),
            "and it is numbered by that shape"
        );
        let pinned = claim(1, 2, SlotAdmission::Pinned, 4, SlotPin::Unnamed);
        let place = slots
            .enter(&pinned, &notices)
            .expect("the same epoch keeps the ledger")
            .expect("a counted ledger is a limit to take a place in");
        let won = slots
            .grant(port(), 1, 2)
            .expect("the head of the line is granted a place");
        assert_eq!(
            won,
            Won {
                slot: 1,
                admission: SlotAdmission::Count,
            },
            "the standing ledger counts, and its shape is what the splice follows (m2)"
        );
        let ticket = place.into_ticket(&pinned, won);
        assert_eq!(
            ticket.splice(),
            None,
            "a `Count` ledger writes no slot number, whatever the request's own row said"
        );
    }

    /// M-7: a catalog count above the connections the port may hold is a capacity the ledger caps,
    /// so no launch argument can grow the gateway's memory.
    #[test]
    fn the_capacity_of_one_ledger_is_capped() {
        assert_eq!(bounded(u32::MAX), MAX_LEDGER_SLOTS);
        assert_eq!(bounded(3), 3);
        let line = ledger(1, SlotAdmission::Count, u32::MAX);
        assert_eq!(line.capacity, MAX_LEDGER_SLOTS);
        let mut line = ledger(1, SlotAdmission::Pinned, u32::MAX);
        let at = claim(1, 4, SlotAdmission::Pinned, u32::MAX, SlotPin::Unnamed);
        line.enter(&at).expect("the place is taken");
        assert_eq!(
            line.grant(4),
            Some(0),
            "the capped count is numbered from its first place"
        );
    }

    /// R-M3-42: the ledger is **epoch-ordered**. A claim of an older epoch is stale and replaces
    /// nothing; a demand of the standing epoch keeps the ledger of the first demand, with the
    /// tickets it holds and the places it queued; and only a claim of a newer launch opens a new
    /// ledger.
    #[test]
    fn a_ledger_is_replaced_only_by_a_newer_epoch() {
        let slots = Slots::new();
        let first = claim(3, 1, SlotAdmission::Count, 2, SlotPin::Unnamed);
        assert_eq!(
            slots.open(&first, 2).expect("the first ledger opens"),
            Opening::Fresh
        );
        assert_eq!(
            slots.grant(port(), 3, 1),
            Some(Won {
                slot: 0,
                admission: SlotAdmission::Count,
            }),
            "one place is taken, and the ledger names its own shape"
        );

        let other = claim(3, 2, SlotAdmission::Pinned, 4, SlotPin::Named(3));
        assert_eq!(
            slots.open(&other, 4).expect("the same epoch keeps"),
            Opening::Kept
        );
        {
            let ledgers = slots.ledger.lock_recover();
            let standing = ledgers.get(&port()).expect("the ledger stands");
            assert_eq!(
                standing.capacity, 2,
                "the first demand of the epoch set the capacity"
            );
            assert_eq!(standing.admission, SlotAdmission::Count, "and its shape");
            assert_eq!(
                standing.held[0],
                Some(1),
                "the ticket it holds is counted all the same"
            );
            assert_eq!(
                standing.queue.len(),
                1,
                "and the place the second claim took is queued"
            );
        }

        let older = claim(2, 9, SlotAdmission::Count, 2, SlotPin::Unnamed);
        assert_eq!(
            slots.open(&older, 2).expect("the older epoch is stale"),
            Opening::Stale
        );
        let newer = claim(4, 10, SlotAdmission::Count, 3, SlotPin::Unnamed);
        assert_eq!(
            slots.open(&newer, 3).expect("the newer epoch replaces"),
            Opening::Fresh
        );
        let ledgers = slots.ledger.lock_recover();
        let standing = ledgers.get(&port()).expect("the ledger stands");
        assert_eq!(standing.epoch, 4, "the launch that moved on counts anew");
        assert_eq!(standing.capacity, 3);
        assert!(
            standing.held.iter().all(Option::is_none),
            "the old launch holds nothing of the new"
        );
    }
}
