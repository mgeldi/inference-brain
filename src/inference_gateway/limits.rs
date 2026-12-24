//! How long a client may take to send a request, to read an answer, and how much of the gateway it
//! may hold: the deadlines and caps of the public inference port, each with the reason for its value.
//!
//! The gateway listens for whoever can reach the configured host, so every wait on a client has an
//! end. A client that sends part of a request and goes quiet holds a connection and, if it could
//! hold more, a slot of the model's admission queue; one that sends a lot holds memory; one that
//! stops reading holds a place on the model. None of that is acceptable for a port that may be
//! shared on a LAN. The values are constants, but for the size of one body, which the catalog sets
//! (`[settings].gateway_max_body_mib`). [`Limits`] carries them to the places that apply them, so a
//! test can lower one for one gateway and wait for its effect instead of for 30 s. The waits of a
//! routed switch — the bound it gives the port to drain, the deadline of its one host call, the
//! queue and readiness bound, the pause before a round the host answered `Waiting` to, and the
//! pace both poll at — are carried
//! in [`Limits`] for the same reason. The pacing of a
//! failure that repeats is here too: [`Backoff`] for an accept loop that keeps failing, and the
//! interval that keeps one kind of event out of the log more than once a minute.

use crate::config::{DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE, GatewayRouting};
use std::io;
use std::time::Duration;

/// The longest a client may take to send the head of a request (the request line and the
/// headers), and to send the next request on an idle connection. hyper's own default; it is
/// configured here because hyper applies it only when a timer is configured, and without a timer
/// a client that sends half a head holds its connection for good. A head is a few hundred bytes,
/// so 30 s is generous for any client and short enough to give a stalled one up.
pub(super) const HEAD_TIMEOUT: Duration = Duration::from_secs(30);

/// The longest the gateway waits for the next piece of a request body. A body that is flowing
/// delivers a piece within milliseconds, even over a slow link; 30 s without a byte is a client
/// that stalled or went away without closing its connection.
pub(super) const BODY_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// The longest a whole request body may take. This is the bound on a client that trickles a byte
/// at a time to stay under [`BODY_IDLE_TIMEOUT`], and the time a 64 MiB upload gets over a link
/// of about 2 Mbit/s.
pub(super) const BODY_TIMEOUT: Duration = Duration::from_secs(300);

/// The largest request body the gateway reads, unless the catalog says otherwise
/// (`[settings].gateway_max_body_mib`, whose default is this many MiB). The body is held in
/// memory, whole, so that the context of a request can be prepared from it and the backend gets a
/// length. 64 MiB is a prompt with hundreds of base64 images; a request that needs more is not
/// one a local model answers in a reasonable time.
pub(super) const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

/// How many bytes of request bodies the gateway holds at once, over all connections: the ones
/// being received and the ones waiting in the queue or being sent on. The limit of one body does
/// not bound this, because the connections do not: 256 of them at 64 MiB are 16 GiB. 512 MiB is
/// eight of the largest bodies, or thousands of ordinary ones, next to a model that already holds
/// most of the machine's memory. A body that does not fit is turned away with a 503, not
/// queued.
pub(super) const MAX_BUFFERED_BODY_BYTES: usize = 512 * 1024 * 1024;

/// How many of those bytes one remote address may hold, a quarter of them. Without a share a single
/// host that can reach the port fills the budget, by declaring bodies it never sends, and every
/// other client is turned away for as long as it keeps doing so; with it the host fills its own
/// share and no more, and three other addresses still have the rest. It is also the largest body a
/// client can be given: one that cannot fit its share could never be sent. The clients on this
/// machine have no share, as they have no share of the connections.
pub(super) const MAX_BUFFERED_BODY_BYTES_PER_PEER: usize = MAX_BUFFERED_BODY_BYTES / 4;

/// How many client connections the gateway has open at once, over all its listeners. A model
/// server has a handful of clients, and the busiest, a swarm of agents, a few dozen; 256 leaves
/// room for all of them and each connection that waits on a backend also holds a loopback socket
/// to it, so the number stays well under a default limit of 1,024 descriptors. A connection over
/// the cap is answered with a 503 and closed.
pub(super) const MAX_CONNECTIONS: usize = 256;

/// How many of those connections one remote address may hold. Without it a single host takes the
/// whole cap, and reopens each connection as its deadline closes it, which leaves nothing for the
/// owner's own agents. A client has no use for more than a handful of connections to one model;
/// 32 leaves room for a team of agents behind one NAT address.
pub(super) const MAX_CONNECTIONS_PER_PEER: usize = 32;

/// The same for a loopback address, the clients on this machine. A local swarm of agents shares one
/// address and is the gateway's main client, so only the cap on all connections applies to it.
pub(super) const MAX_CONNECTIONS_PER_LOOPBACK: usize = MAX_CONNECTIONS;

/// The longest the accept loop waits to write the 503 to a connection over the cap. A socket that
/// was just accepted is writable at once; the bound is for the day it is not, so that a refusal
/// can never stall the loop that accepts the connections which are not refused.
pub(super) const REFUSAL_WRITE_TIMEOUT: Duration = Duration::from_secs(1);

/// How long the gateway keeps writing to a client that is not taking what it is sent. The wait
/// starts when the socket will not take more, and ends when the client has read
/// [`RESPONSE_STALL_PROGRESS_BYTES`]; a streaming answer that is merely slow never fills the socket
/// and never starts it. A client that stops reading, or reads a byte a minute, is dropped after
/// this, so that it cannot pin a place on the model for as long as it likes. Two minutes is long
/// enough for any client that is alive and busy.
pub(super) const RESPONSE_STALL_TIMEOUT: Duration = Duration::from_secs(120);

/// How long the backend may still finish an answer whose client has closed its connection. Many
/// clients close on the last chunk they need, a moment before the backend's own end: that answer
/// is finished and not cancelled. After it the connection to the backend is closed, which is what
/// tells an engine to stop.
pub(super) const CLIENT_LEFT_GRACE: Duration = Duration::from_millis(100);

/// How much a client must read within [`RESPONSE_STALL_TIMEOUT`] to be reading at all.
pub(super) const RESPONSE_STALL_PROGRESS_BYTES: usize = 4096;

/// The lingering close of a client connection: after the last answer the write half is
/// shut, and what the client still sends — the body of a request refused before it was read, a
/// 401 or the 503 of a stopped port — is read and thrown away until the client closes, for at most
/// this long and this many bytes. A socket closed with unread bytes in its receive buffer is reset,
/// and Windows then throws away the answer the client had not read yet.
pub(super) const LINGER_TIME: Duration = Duration::from_secs(2);
/// The most a lingering close reads and throws away; see [`LINGER_TIME`].
pub(super) const LINGER_BYTES: usize = 16 * 1024 * 1024;

/// The largest answer the gateway reads whole, to verify the model that sent it (the identity rule
/// of the routing): an answer of a request that did not ask for a stream is one JSON document of a
/// declared length, and the gateway holds it in memory to read its `model`. Four MiB is a hundred
/// times the answer a local model writes in one completion; an answer over it is relayed frame by
/// frame and stays unverified, which is what it has always been. The point of the cap is the memory
/// the gateway holds per request in flight, so it is not the size of a request body.
pub(super) const MAX_VERIFIED_ANSWER_BYTES: usize = 4 * 1024 * 1024;

/// How many requests may wait for a slot on one endpoint, beyond the slots the launch states (or
/// the gateway's quota for a pool). A slot is freed by a stream's upstream EOF, so the line moves
/// on its own; a request that finds the line as full as it is allowed to be is refused with the
/// capacity hint, and is not queued into a second one.
pub(super) const SLOT_QUEUE: usize = 64;

/// The `Retry-After` of a 503 for a connection or a body over a cap: the connections and bodies
/// that count are mostly requests in flight and idle ones, so a place is soon free.
pub(super) const CAPACITY_RETRY_AFTER_SECS: u32 = 1;

/// The `Retry-After` of a 503 while a GPU lease is active. A lease is a client's own GPU job, which
/// lasts minutes, so asking again every few seconds only adds load.
pub(super) const LEASE_RETRY_AFTER_SECS: u32 = 30;

/// The `Retry-After` of a 503 while the port is switching the model a routed request asked for,
/// and of the 503 for a switch that did not start in its bound: the same half minute, because both
/// are a lifecycle step that ends, and the one number a client of this port acts on for both.
pub(super) const SWITCH_RETRY_AFTER_SECS: u32 = 30;

/// The longest a routed switch waits for the port to drain under its fence before it gives the
/// client the 503 `model_switching`. A stream is what keeps a port busy: a client that stops
/// reading is cut off at [`RESPONSE_STALL_TIMEOUT`] (120 s) and a live stream ends sooner, so
/// 60 s covers the streams a working port is finishing. Past it the streams are alive, and it is
/// the switch that must wait: the client is told to ask again in 30 s, and the streams it queued
/// behind finish in peace.
pub(super) const SWITCH_WAIT: Duration = Duration::from_secs(60);

/// The longest the routed switch's **host call** may stand: the lifecycle step on the
/// blocking thread — the credentials read, the preflight, the stop and the start — from the
/// moment the fence is taken into the task to the answer it lands. This is not the drain bound:
/// [`SWITCH_WAIT`] (60 s) bounds the *waiting for a quiet endpoint*, a leaf read of the gate on
/// the async side, and every round of the attempt is inside it. A step that runs past **this**
/// bound is one that stopped answering at all, and only it ends a switch: the requests that
/// wait for it get the 503 `model_switching` with `Retry-After: 30`, the deadline reaches the
/// event log, and the fence stays with the call that owns it (R-6) until the host returns, which
/// settles it exactly as it always did. Ten minutes is longer than any launch of a local model
/// and shorter than the life of a wedged lifecycle step.
pub(super) const SWITCH_DEADLINE: Duration = Duration::from_secs(600);

/// The dwell over a freshly ready model (the catalog's default,
/// `[settings].gateway_switch_dwell_secs`): a model that just became ready is worth keeping —
/// the switch that follows it within half a minute is the ping-pong the throughput limit of
/// `docs/operation.md` is about. A busy endpoint inside the dwell answers 503 `switch_dwell`
/// with the seconds left; an idle one switches at once.
pub(super) const SWITCH_DWELL: Duration = Duration::from_secs(30);

/// How long a routed switch to a target is refused after that target's switch failed: a switch
/// that failed is asked for again in half a minute, not every request. The answer is the 503
/// `switch_backoff` with these seconds as its `Retry-After`.
pub(super) const SWITCH_BACKOFF: Duration = Duration::from_secs(30);

/// The longest a request waits for its turn in the admission queue and for the model to become
/// ready: 30 minutes, because a model that is loading can take minutes, and a request that has
/// paid for its upload is not thrown away for that. It ends in a 504 `queue_timeout` with no
/// `Retry-After`: the answer says this request gave up, not when to ask again. It is a limit and
/// not a constant in the code path, so a test lowers it and waits for the effect (see [`Limits`]).
pub(super) const QUEUE_TIMEOUT: Duration = Duration::from_secs(1800);

/// The pace of the rounds of one switch attempt: after the host answers `Waiting` — the endpoint
/// is not its quiet fenced self, a lifecycle step is moving, the lock budget ran out — the
/// attempt hands its fence back, waits this long, and asks for the fence again. Longer
/// than [`POLL_INTERVAL`], which paces a *wait*, and shorter than [`SWITCH_WAIT`], which bounds
/// the whole attempt: a round that cost nothing would fence and reopen the endpoint at every
/// poll of the drain, and the drain would be the least of its costs.
pub(super) const SWITCH_RETRY: Duration = Duration::from_millis(250);

/// The poll of the waits that have nothing to be woken by: the readiness loop of a request that
/// waits for its turn, and the fence and drain of a routed switch that waits for the endpoint to
/// empty. The drain is a leaf read of the hibernation `State` on the async side — no host call
/// and no blocked thread — so 20 ms is the pace at which the gate is asked, not a bound on
/// anything: the bound is [`QUEUE_TIMEOUT`] and [`SWITCH_WAIT`].
pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// The first wait after an accept failure, and the most the accept loop will ever wait: the
/// doubling is there for a shortage that lasts (descriptors, process and thread limits), not for
/// one that is over. An accept loop that hammers a failing `accept` takes CPU the model needs.
pub(super) const ACCEPT_BACKOFF_START: Duration = Duration::from_millis(50);
pub(super) const ACCEPT_BACKOFF_MAX: Duration = Duration::from_secs(1);

/// One event-log entry per accept failure kind per interval, however often it recurs.
pub(super) const ACCEPT_REPORT_INTERVAL: Duration = Duration::from_secs(60);

/// Waiting time after consecutive accept failures: 50 ms, doubling to 1 s. A connection that
/// was aborted before it was accepted, or an interrupted call, says nothing about the
/// listener and is retried at once.
pub(super) struct Backoff {
    next: Duration,
}

impl Backoff {
    pub(super) fn new() -> Self {
        Self {
            next: ACCEPT_BACKOFF_START,
        }
    }
    /// The wait before the next accept, or `None` to retry at once.
    pub(super) fn after(&mut self, error: &io::Error) -> Option<Duration> {
        if matches!(
            error.kind(),
            io::ErrorKind::ConnectionAborted | io::ErrorKind::Interrupted
        ) {
            return None;
        }
        let delay = self.next;
        self.next = delay.saturating_mul(2).min(ACCEPT_BACKOFF_MAX);
        Some(delay)
    }
    pub(super) fn reset(&mut self) {
        self.next = ACCEPT_BACKOFF_START;
    }
}

/// The limits one gateway applies. The constants above, unless the catalog or a test says
/// otherwise. The durations a request's own path is bounded by — the queue and readiness wait,
/// the drain wait of a routed switch, the deadline of its one host call, the dwell over a freshly
/// ready model, the backoff after a switch that failed, the pause before a round that was
/// answered `Waiting`, and the pace the waits poll at — are carried here, so a test lowers one
/// for one gateway and waits for its effect instead of for 30 minutes. The `Retry-After` seconds
/// are not: the answer that names them is built from the state of the launch, where no gateway's
/// limits are at hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    pub(super) head_timeout: Duration,
    pub(super) body_idle_timeout: Duration,
    pub(super) body_timeout: Duration,
    pub(super) body_bytes: usize,
    pub(super) body_budget: usize,
    pub(super) body_peer_budget: usize,
    pub(super) connections: usize,
    pub(super) peer_connections: usize,
    pub(super) loopback_connections: usize,
    /// How many requests may wait for a place in the slot ledger of one endpoint ([`SLOT_QUEUE`]).
    pub(super) slot_queue: usize,
    pub(super) response_stall_timeout: Duration,
    pub(super) queue_timeout: Duration,
    pub(super) switch_wait: Duration,
    /// How long the routed switch's **host call** may stand:
    /// `[settings].gateway_switch_deadline_secs`. Beside [`switch_wait`], which bounds the
    /// drain of the endpoint and the rounds of the attempt: this one bounds the one lifecycle
    /// step the attempt takes, on the blocking thread, and its expiry answers the waiters
    /// without taking the fence back.
    pub(super) switch_deadline: Duration,
    pub(super) switch_dwell: Duration,
    pub(super) switch_backoff: Duration,
    /// `[settings].gateway_switch_max_per_minute`: the routed switches one gateway
    /// may start in a minute, `0` for no limit. The window itself lives in `switch_limit`.
    pub(super) switch_max_per_minute: u64,
    /// `[settings].gateway_routing`: whether a name the port does not answer for is a switch
    /// (`route`, the default), a 409 `model_not_served` (`fixed`) or served by the model that
    /// runs (`loaded`). A policy and not a limit, carried here because every request path already
    /// reads the gateway's `Limits`.
    pub(super) routing: GatewayRouting,
    pub(super) switch_retry: Duration,
    pub(super) poll_interval: Duration,
}

impl Limits {
    pub(crate) const DEFAULT: Self = Self {
        head_timeout: HEAD_TIMEOUT,
        body_idle_timeout: BODY_IDLE_TIMEOUT,
        body_timeout: BODY_TIMEOUT,
        body_bytes: MAX_BODY_BYTES,
        body_budget: MAX_BUFFERED_BODY_BYTES,
        body_peer_budget: MAX_BUFFERED_BODY_BYTES_PER_PEER,
        connections: MAX_CONNECTIONS,
        peer_connections: MAX_CONNECTIONS_PER_PEER,
        loopback_connections: MAX_CONNECTIONS_PER_LOOPBACK,
        slot_queue: SLOT_QUEUE,
        response_stall_timeout: RESPONSE_STALL_TIMEOUT,
        queue_timeout: QUEUE_TIMEOUT,
        switch_wait: SWITCH_WAIT,
        switch_deadline: SWITCH_DEADLINE,
        switch_dwell: SWITCH_DWELL,
        switch_backoff: SWITCH_BACKOFF,
        switch_max_per_minute: DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE,
        routing: GatewayRouting::Route,
        switch_retry: SWITCH_RETRY,
        poll_interval: POLL_INTERVAL,
    };

    /// The limits of the catalog: a largest body of `bytes`, which the share of one address caps,
    /// the dwell of the routed switch in seconds (`[settings].gateway_switch_dwell_secs`,
    /// where `0` means no dwell), the switch rate limit in switches per minute
    /// (`[settings].gateway_switch_max_per_minute`, R-M3-38, where `0` means no limit), and
    /// the deadline of the switch's host call in seconds
    /// (`[settings].gateway_switch_deadline_secs`, R-M3-50, `0` refused at the load); every
    /// other limit is a constant of this module.
    pub(super) fn from_catalog(
        bytes: usize,
        switch_dwell_secs: u64,
        switch_max_per_minute: u64,
        switch_deadline_secs: u64,
    ) -> Self {
        Self {
            body_bytes: bytes.min(Self::DEFAULT.body_peer_budget),
            switch_dwell: Duration::from_secs(switch_dwell_secs),
            switch_max_per_minute,
            switch_deadline: Duration::from_secs(switch_deadline_secs),
            ..Self::DEFAULT
        }
    }

    /// These limits with the catalog's routing word (`[settings].gateway_routing`).
    pub(crate) const fn with_routing(self, routing: GatewayRouting) -> Self {
        Self { routing, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{
        DEFAULT_GATEWAY_MAX_BODY_MIB, DEFAULT_GATEWAY_SWITCH_DEADLINE_SECS,
        DEFAULT_GATEWAY_SWITCH_DWELL_SECS, DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE,
    };

    #[test]
    fn the_catalog_default_for_one_body_is_the_limit_the_gateway_uses_without_a_catalog() {
        assert_eq!(
            u64::try_from(MAX_BODY_BYTES).unwrap(),
            DEFAULT_GATEWAY_MAX_BODY_MIB * 1024 * 1024
        );
    }

    #[test]
    fn one_body_never_may_be_larger_than_the_share_of_an_address() {
        let huge = Limits::from_catalog(
            usize::MAX,
            DEFAULT_GATEWAY_SWITCH_DWELL_SECS,
            DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE,
            DEFAULT_GATEWAY_SWITCH_DEADLINE_SECS,
        );
        assert_eq!(huge.body_bytes, MAX_BUFFERED_BODY_BYTES_PER_PEER);
        assert_eq!(MAX_BUFFERED_BODY_BYTES_PER_PEER, 128 * 1024 * 1024);
        let small = Limits::from_catalog(
            1024,
            DEFAULT_GATEWAY_SWITCH_DWELL_SECS,
            DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE,
            DEFAULT_GATEWAY_SWITCH_DEADLINE_SECS,
        );
        assert_eq!(small.body_bytes, 1024);
        assert_eq!(small.body_budget, MAX_BUFFERED_BODY_BYTES);
    }

    /// The dwell and the backoff are the catalog's and a test's to move: `from_catalog` carries
    /// the catalog's seconds, and a lowered value answers with its own window.
    #[test]
    fn the_catalog_dwell_rides_the_limits_and_zero_means_no_dwell() {
        assert_eq!(
            Limits::DEFAULT.switch_dwell,
            Duration::from_secs(DEFAULT_GATEWAY_SWITCH_DWELL_SECS)
        );
        assert_eq!(
            Limits::DEFAULT.switch_backoff,
            Duration::from_secs(DEFAULT_GATEWAY_SWITCH_DWELL_SECS)
        );
        let quick = Limits::from_catalog(
            MAX_BODY_BYTES,
            7,
            DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE,
            DEFAULT_GATEWAY_SWITCH_DEADLINE_SECS,
        );
        assert_eq!(quick.switch_dwell, Duration::from_secs(7));
        assert_eq!(quick.switch_backoff, SWITCH_BACKOFF);
        assert_eq!(
            Limits::DEFAULT.switch_max_per_minute,
            DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE
        );
        let off = Limits::from_catalog(MAX_BODY_BYTES, 0, 0, DEFAULT_GATEWAY_SWITCH_DEADLINE_SECS);
        assert_eq!(off.switch_dwell, Duration::ZERO);
        assert_eq!(off.switch_max_per_minute, 0, "zero is no limit");
    }

    /// The host call's deadline is the catalog's default, and the catalog's seconds
    /// ride it — beside the drain bound of [`SWITCH_WAIT`], which it is not: the drain is the
    /// wait for a quiet endpoint, this is the bound on the step the quiet endpoint asks for.
    #[test]
    fn the_host_calls_deadline_is_the_catalogs_default_and_the_catalogs_number() {
        assert_eq!(
            Limits::DEFAULT.switch_deadline,
            Duration::from_secs(DEFAULT_GATEWAY_SWITCH_DEADLINE_SECS)
        );
        assert_eq!(
            SWITCH_DEADLINE,
            Duration::from_secs(DEFAULT_GATEWAY_SWITCH_DEADLINE_SECS)
        );
        assert!(
            SWITCH_DEADLINE > SWITCH_WAIT,
            "the deadline bounds the host call, the drain bound bounds the rounds before it"
        );
        let quick = Limits::from_catalog(
            MAX_BODY_BYTES,
            DEFAULT_GATEWAY_SWITCH_DWELL_SECS,
            DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE,
            1,
        );
        assert_eq!(quick.switch_deadline, Duration::from_secs(1));
        assert_eq!(quick.switch_wait, SWITCH_WAIT);
    }
}
