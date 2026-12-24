//! Stable loopback endpoint: admission begins once the request has been received, ends at EOF.
//!
//! The gateway reaches the model lifecycle only through [`GatewayHost`]; the daemon implements it
//! on the supervisor (`supervisor::gateway_host`), so this module does not import the supervisor.
//!
//! A request is read whole before it is admitted (`body`), so a slow client holds a connection,
//! which is capped, and never a queue place; its body's memory is bounded across all connections
//! (`budget`) and per address (`peers`: the cap is the peer's **own** address — `::1` and a mapped
//! `::ffff:127.0.0.1` are this machine; only a non-loopback IPv6 peer is keyed by its /64).
//! The host's tree is charged beside the body (`parse_cost`); no tree, no charge.
//! A request's `model` is routed between the body and the admission (`routing`); the head check of
//! `auth` runs **before the body is read** (token, `Host`, `Origin` — R-8, BC-11; a port whose
//! keyring gave no token answers 503 to everyone), and a name the port does not answer for
//! is the switch (`switching`) — **one place** in the switch window, taken atomically when the
//! attempt opens, then fence on the hibernation `State`, drain on leaf reads of the gate,
//! the host called once per round on a blocking thread, and the ticket taken after the switch,
//! under the epoch it moved. The port answers its health (`reply`) and its list and document
//! (`model_list`) itself; a client that stops reading is cut off (`client_socket`),
//! the caps are in `limits`, `relay` and `forward` carry a backend's answer, and `slots` counts it
//! (R-9) at the place `pinning` wrote in; every answer has one shape.
//!
//! Lock order: the host's lifecycle lock (the Supervisor lock), held by callers of `ensure_host`
//! and inside every `GatewayHost` call, is outermost. The routed switch's fence is the
//! hibernation `State` — a leaf the gateway takes on the async side, without the Supervisor
//! lock, and the switch's guard hands it back (`switching`); the host's lifecycle lock is taken
//! once per round, on a blocking thread, bounded by what the switch has left of its bound.
//! The `listeners` map, the `connections` set, the `events` log, the `notices` throttle, the
//! `peers` counts, the `slots` ledger, the `counters`, the `role_usage` day figures, the `routing`
//! cache and the `switches`, `switch_backoffs`, `switch_fences`, `switch_starts` and
//! `switch_limit` leaves are leaves: each is taken for one statement, none is held while another
//! is taken, and none across an `.await`, DNS, disk, network, a bind, the switch, or the wait for
//! a slot. The head policy (`auth`) is an `Arc`, read, never locked; the bearer token lives in
//! it and in the keyring (`daemon::gateway_token`) and in nothing an event, an answer, a log, the
//! `GET /gateway` read, a `Debug` or a `Display` can reach.

use crate::hibernation::{Hibernation, RememberedTarget};
use crate::launch::plan::Listen;
use crate::protocol::routing::RoutingView;
pub(crate) use crate::protocol::routing::{SwitchAnswer, SwitchTarget};
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventLog, EventSeverity};
use crate::units::{Port, saturating_u16};
use hyper::body::{Bytes, Incoming};
use hyper::{Request, Response};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::task::JoinSet;

// The test modules of this gateway read these four through `use super::*`: the address a fake
// backend binds, the body trait of an answer a test collects, the frames of a relayed response,
// and the channel a drain is built on. The production path imports what it uses in `forward`,
// `relay` and `routing`.
#[cfg(all(test, unix))]
use http_body_util::BodyExt;
#[cfg(all(test, unix))]
use std::net::Ipv4Addr;

mod auth;
mod bind;
mod body;
mod budget;
mod catalog;
mod client_socket;
mod context;
mod counters;
mod error;
mod forward;
mod limits;
mod listen;
mod model_list;
mod notices;
mod paused_load;
mod peers;
mod pinning;
mod raw_reply;
mod relay;
mod reply;
pub(crate) mod retire;
mod role_usage;
mod routes;
mod routing;
mod slots;
mod switch_landing;
mod switch_limit;
mod switching;
pub(crate) use auth::{Auth, GatewayToken, TOKEN_CREDENTIAL};
pub(crate) use bind::bind_exclusively;
#[cfg(all(test, unix))]
use bind::bind_with_retry;
use bind::{bind_public_addresses, resolve_public_host};
pub(crate) use budget::{Allowance, CountError, Counted, ParseCharge, ParseRoom, charged};
use budget::{BodyBudget, Held, Reservation};
pub(crate) use catalog::GatewayCatalog;
use client_socket::{ClientSocket, Owed};
pub(crate) use context::{ContextPrepared, ContextRequest};
use counters::RequestCounters;
use error::ClientGone;
pub(crate) use error::{GatewayError, ListenError};
use forward::Forward;
pub(crate) use limits::Limits;
use limits::{ACCEPT_REPORT_INTERVAL, Backoff, CAPACITY_RETRY_AFTER_SECS, REFUSAL_WRITE_TIMEOUT};
use notices::{FailureKind, Notices, ReportThrottle, record_gateway_event};
use peers::{PeerCounts, PeerSlot, Refusal};
use reply::{error_reply, unavailable_reply, unloaded_reply};
use role_usage::RoleUsage;
use routes::{classify, is_inference};
use routing::Served;
use slots::Slots;
use switch_limit::SwitchLimit;

type Error = Box<dyn std::error::Error + Send + Sync>;
type ProxyBody = http_body_util::combinators::UnsyncBoxBody<Bytes, Error>;

/// How far the private (backend) port lies from the public one, and how many nonzero ports the
/// permutation turns in.
const PRIVATE_OFFSET: u32 = 10_000;
const PORT_COUNT: u32 = 65_535;

pub(crate) fn private_port(public: Port) -> Result<Port, ListenError> {
    if public.get() == 0 {
        return Err(ListenError::PublicPortZero);
    }
    // A permutation of all nonzero ports; stable across daemon/model restarts.
    Ok(Port::from(saturating_u16(u64::from(
        (u32::from(public.get()) - 1 + PRIVATE_OFFSET) % PORT_COUNT + 1,
    ))))
}

/// The public port whose derived backend port is `private`: the inverse of [`private_port`]. A
/// daemon that serves it keeps `private` for its own engine, so a launch of another daemon does
/// not take it (`supervisor::backend_port`). `None` for port 0, which no public port maps to.
pub(crate) fn public_port_of(private: Port) -> Option<Port> {
    let private = u32::from(private.get());
    (private != 0).then(|| {
        Port::from(saturating_u16(u64::from(
            (private - 1 + PORT_COUNT - PRIVATE_OFFSET) % PORT_COUNT + 1,
        )))
    })
}

/// What the gateway needs from whoever owns the model lifecycle. Every call may take the
/// lifecycle lock, so the gateway makes them from blocking threads, except `refresh_readiness`,
/// which must never wait.
pub(crate) trait GatewayHost: Send + Sync {
    /// Prepares the conversation state of an admitted inference request before it is forwarded.
    fn prepare_context(&self, request: &ContextRequest) -> Result<ContextPrepared, GatewayError>;
    /// Called once the response of a request that prepared context has been drained to its end.
    fn complete_context(&self, epoch: u64, prepared: &ContextPrepared);
    /// Starts the remembered target if the requesting permit still owns the wake.
    fn wake_hibernated(&self, target: RememberedTarget, epoch: u64) -> Result<(), GatewayError>;
    /// Lets the host promote a starting backend to ready. Skipped when the host is busy: the
    /// gateway calls it from an async task, so it must not block.
    fn refresh_readiness(&self);
    /// What the host's catalog knows of the state it is in: every routable model with its names,
    /// role names and slot facts. Takes the lifecycle lock, so the gateway asks on a blocking thread
    /// and publishes the answer into its own cache, which the routing path reads (`routing`).
    fn routing_view(&self) -> Arc<RoutingView>;
    /// Fences this endpoint and switches it to `target`, under the quiet-endpoint rule (R-6), on a
    /// blocking thread: `Waiting` is a port that is not quiet, and the gateway asks again inside
    /// its `limits.switch_wait`.
    fn switch_to(&self, target: &SwitchTarget) -> Result<SwitchAnswer, GatewayError>;
}

pub(crate) struct GatewayPorts {
    runtime: tokio::runtime::Runtime,
    listeners: Mutex<HashMap<Port, PublicListener>>,
    connections: Arc<Mutex<JoinSet<()>>>,
    events: Arc<Mutex<EventLog>>,
    notices: Arc<Notices>,
    limits: Limits,
    budget: Arc<BodyBudget>,
    peers: Arc<PeerCounts>,
    /// The slot ledger (R-9): what each endpoint admits at once, downstream of the gate's
    /// admission. A leaf, taken for one statement and never across an `.await`.
    slots: Arc<Slots>,
    /// What the port counted of the requests it proxied (`counters`): a leaf.
    counters: Arc<RequestCounters>,
    /// The current local day's requests per name and routed switches (`role_usage`): a leaf.
    role_usage: Arc<RoleUsage>,
    host: Weak<dyn GatewayHost>,
    admission: Hibernation,
    /// The last routing view the host published: the leaf the async path reads, and the only way
    /// the catalog knowledge of `supervisor` reaches this module. An `Arc`, so every listener hands
    /// the same cache to the connections it accepts. `routing_refresh` says a refresh is running:
    /// one at a time, so a lifecycle lock held by a long start costs one blocking thread.
    routing: Arc<Mutex<Arc<RoutingView>>>,
    routing_refresh: Arc<AtomicBool>,
    /// The routed switch (`switching`): attempts in flight per `(endpoint, model)`, targets whose
    /// last switch failed, and the admitted counts the tests read — leaves, never across `.await`.
    switches: switching::Attempts,
    switch_backoffs: Arc<switching::Backoffs>,
    switch_fences: Arc<Mutex<Vec<u64>>>,
    switch_starts: Arc<Mutex<Vec<u64>>>,
    /// The head policy of every request (`auth`), built once, read, never locked.
    auth: Arc<Auth>,
    /// The global routed-switch rate limit: a leaf, one statement, no `.await`.
    switch_limit: Arc<SwitchLimit>,
}
#[derive(Debug)]
struct PublicListener {
    host: String,
    private: Port,
    task: tokio::task::JoinHandle<()>,
}
impl std::fmt::Debug for GatewayPorts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GatewayPorts")
            .field("listeners", &self.listeners)
            .finish_non_exhaustive()
    }
}
impl GatewayPorts {
    /// A gateway with the default limits and no token, for a test; the daemon's takes the
    /// catalog's (`catalog`), and keeps `host` only weakly.
    #[cfg(all(test, unix))]
    pub(crate) fn new<H: GatewayHost + 'static>(
        host: &Arc<H>,
        events: Arc<Mutex<EventLog>>,
        admission: Hibernation,
    ) -> Result<Arc<Self>, ListenError> {
        Self::with_limits(host, events, admission, Limits::DEFAULT)
    }
    /// A gateway that applies `limits` and no auth: every test fixture of the port before the
    /// token, and `gateway_auth = off`.
    #[cfg(all(test, unix))]
    fn with_limits<H: GatewayHost + 'static>(
        host: &Arc<H>,
        events: Arc<Mutex<EventLog>>,
        admission: Hibernation,
        limits: Limits,
    ) -> Result<Arc<Self>, ListenError> {
        Self::build(host, events, admission, limits, Auth::open())
    }
    /// The one builder: the limits of [`limits`] — the catalog's through
    /// [`catalog`] — and the head policy of [`auth`].
    fn build<H: GatewayHost + 'static>(
        host: &Arc<H>,
        events: Arc<Mutex<EventLog>>,
        admission: Hibernation,
        limits: Limits,
        auth: Arc<Auth>,
    ) -> Result<Arc<Self>, ListenError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(ListenError::Runtime)?;
        let host: Weak<H> = Arc::downgrade(host);
        Ok(Arc::new(Self {
            runtime,
            listeners: Mutex::new(HashMap::new()),
            connections: Arc::new(Mutex::new(JoinSet::new())),
            notices: Arc::new(Notices::new(Arc::clone(&events))),
            budget: BodyBudget::with_share(limits.body_budget, limits.body_peer_budget),
            peers: PeerCounts::new(),
            slots: Slots::new(),
            counters: RequestCounters::new(),
            role_usage: RoleUsage::new(),
            events,
            limits,
            host,
            admission,
            routing: Arc::new(Mutex::new(RoutingView::empty())),
            routing_refresh: Arc::new(AtomicBool::new(false)),
            switches: Arc::new(Mutex::new(HashMap::new())),
            switch_backoffs: Arc::new(Mutex::new(HashMap::new())),
            switch_fences: Arc::new(Mutex::new(Vec::new())),
            switch_starts: Arc::new(Mutex::new(Vec::new())),
            switch_limit: SwitchLimit::new(limits.switch_max_per_minute),
            auth,
        }))
    }
    #[cfg(all(test, unix))]
    pub(crate) fn ensure(&self, public: Port) -> Result<Port, ListenError> {
        self.ensure_host(public, "127.0.0.1")
    }
    /// Makes the public side of a launch (`PlanFacts::listen`) listen.
    pub(crate) fn ensure_listen(&self, listen: &Listen) -> Result<Port, ListenError> {
        self.ensure_host(listen.public_port, &listen.public_host)
    }
    /// Makes `public` listen on `host`. A live listener on that host is left alone; a dead one,
    /// or one on another host, is replaced. Callers are serialised by the lifecycle lock.
    pub(crate) fn ensure_host(&self, public: Port, host: &str) -> Result<Port, ListenError> {
        self.replace_listener(public, host, |taken| {
            self.bind_public(&taken.host, &taken.addresses, public, taken.private)
        })
    }
    /// Whether `public` already has a live listener on `host`; an error when a private
    /// backend port would collide with a public endpoint.
    fn already_listening(
        &self,
        public: Port,
        private: Port,
        host: &str,
    ) -> Result<bool, ListenError> {
        let listeners = self.listeners.lock_recover();
        if listeners
            .get(&public)
            .is_some_and(|listener| listener.host == host && !listener.task.is_finished())
        {
            return Ok(true);
        }
        if listeners.contains_key(&private)
            || listeners
                .values()
                .any(|listener| listener.private == public)
        {
            return Err(ListenError::PortCollision);
        }
        Ok(false)
    }
    /// Stops the previous accept task and waits until its socket is closed; the established
    /// connections keep running. Returns the host it served.
    fn retire(&self, public: Port, previous: PublicListener) -> String {
        if previous.task.is_finished() {
            record_gateway_event(
                &self.events,
                EventKind::GatewayListenerRespawned,
                EventSeverity::Warn,
                format!(
                    "public inference listener on {}:{public} had ended; binding it again",
                    previous.host
                ),
            );
        }
        previous.task.abort();
        self.runtime.block_on(async {
            // best effort: an aborted accept task reports a cancellation, which is the intent
            let _ = previous.task.await;
        });
        previous.host
    }
    /// The publish rule of `auth` on the addresses a bind resolved: an open
    /// port is bound on the loopback only. [`Self::take_over`] asks it for **every** path — the
    /// bind of `ensure_host` and the hand-over of `serve_on` — before the old listener moves, and
    /// `bind_public` asks it again at the bind, because the path that puts a previous listener
    /// back resolves its host a second time. No path escapes it.
    fn publishable(&self, host: &str, addresses: &[SocketAddr]) -> Result<(), ListenError> {
        let loopback = addresses.iter().all(|address| address.ip().is_loopback());
        if self.auth.can_publish(loopback) {
            return Ok(());
        }
        Err(ListenError::NotPublished {
            host: host.to_owned(),
        })
    }
    fn bind_public(
        &self,
        host: &str,
        addresses: &[SocketAddr],
        public: Port,
        private: Port,
    ) -> Result<PublicListener, ListenError> {
        self.publishable(host, addresses)?;
        let listener = bind_public_addresses(addresses)
            .map_err(|source| ListenError::bind(host, public, source))?;
        self.attach(listener, host, public, private)
    }
    /// Puts a previous listener back on the host it served; the publish rule is at the bind.
    fn restore_previous(&self, host: &str, public: Port, private: Port) -> Result<(), ListenError> {
        let addresses = resolve_public_host(host, public)?;
        let listener = self.bind_public(host, &addresses, public, private)?;
        self.track(public, listener);
        Ok(())
    }
    /// Records `listener` as the one serving `public`. Callers are serialised by the lifecycle
    /// lock and remove the previous entry first, so nothing is found here; an entry found anyway
    /// is aborted, because a dropped `JoinHandle` detaches its accept task for good.
    fn track(&self, public: Port, listener: PublicListener) {
        let replaced = self.listeners.lock_recover().insert(public, listener);
        if let Some(replaced) = replaced {
            replaced.task.abort();
        }
    }
    fn accept_env(&self, public: Port, private: Port, bound_host: &str) -> AcceptEnv {
        AcceptEnv {
            context: ConnectionContext {
                public,
                private,
                bound_host: Arc::from(bound_host),
                peer: IpAddr::from([0, 0, 0, 0]),
                auth: Arc::clone(&self.auth),
                switch_limit: Arc::clone(&self.switch_limit),
                host: self.host.clone(),
                admission: self.admission.clone(),
                limits: self.limits,
                notices: Arc::clone(&self.notices),
                budget: Arc::clone(&self.budget),
                slots: Arc::clone(&self.slots),
                counters: Arc::clone(&self.counters),
                role_usage: Arc::clone(&self.role_usage),
                body_peer: None,
                routing: Arc::clone(&self.routing),
                routing_refresh: Arc::clone(&self.routing_refresh),
                switches: Arc::clone(&self.switches),
                switch_backoffs: Arc::clone(&self.switch_backoffs),
                switch_fences: Arc::clone(&self.switch_fences),
                switch_starts: Arc::clone(&self.switch_starts),
            },
            connections: Arc::clone(&self.connections),
            peers: Arc::clone(&self.peers),
            events: Arc::clone(&self.events),
        }
    }
    fn spawn_listener(
        &self,
        listener: TcpListener,
        public: Port,
        private: Port,
        listener_host: &str,
    ) -> Result<tokio::task::JoinHandle<()>, ListenError> {
        let env = self.accept_env(public, private, listener_host);
        let _entered = self.runtime.enter();
        let listener =
            tokio::net::TcpListener::from_std(listener).map_err(ListenError::Register)?;
        Ok(self.runtime.spawn(accept_loop(listener, env)))
    }
}
impl Drop for GatewayPorts {
    fn drop(&mut self) {
        // Listeners first, so nothing is accepted while the connections are being aborted.
        for listener in self.listeners.lock_recover().values() {
            listener.task.abort();
        }
        self.connections.lock_recover().abort_all();
    }
}

/// Everything one listener hands to the connections it accepts.
#[derive(Clone)]
struct ConnectionContext {
    public: Port,
    private: Port,
    /// The bound host of this listener: the address the `Host` rule of `auth` compares with.
    bound_host: Arc<str>,
    /// The canonical peer address of the connection (`auth`, `peers` BC-12).
    peer: IpAddr,
    /// The head policy, shared by every connection of every listener (`auth`).
    auth: Arc<Auth>,
    /// The gateway's global switch rate limit (`switch_limit`).
    switch_limit: Arc<SwitchLimit>,
    host: Weak<dyn GatewayHost>,
    admission: Hibernation,
    limits: Limits,
    notices: Arc<Notices>,
    budget: Arc<BodyBudget>,
    /// The gateway's slot ledger, shared with every connection of every listener (`slots`).
    slots: Arc<Slots>,
    /// The gateway's request counters, shared with every connection (`counters`).
    counters: Arc<RequestCounters>,
    /// The gateway's day figures, shared with every connection (`role_usage`).
    role_usage: Arc<RoleUsage>,
    /// The remote address whose share of the budget this connection's bodies count against: none
    /// for a client on this machine, and none until the connection is accepted.
    body_peer: Option<IpAddr>,
    /// The routing cache and its refresh flag, shared with every connection of every listener
    /// (`routing`).
    routing: Arc<Mutex<Arc<RoutingView>>>,
    routing_refresh: Arc<AtomicBool>,
    /// The routed switch's leaves, shared with every connection (`switching`).
    switches: switching::Attempts,
    switch_backoffs: Arc<switching::Backoffs>,
    switch_fences: Arc<Mutex<Vec<u64>>>,
    switch_starts: Arc<Mutex<Vec<u64>>>,
}
/// What an accept loop shares with its gateway.
struct AcceptEnv {
    context: ConnectionContext,
    connections: Arc<Mutex<JoinSet<()>>>,
    peers: Arc<PeerCounts>,
    events: Arc<Mutex<EventLog>>,
}
impl AcceptEnv {
    /// Starts serving `stream` as a tracked task, unless the gateway holds as many connections
    /// as its limit allows, or `peer` holds as many as it may: then the stream is handed back to
    /// be refused. Finished tasks are reaped first, so the count is of live connections.
    fn spawn_connection(
        &self,
        stream: TcpStream,
        peer: IpAddr,
    ) -> Result<(), (TcpStream, Refusal)> {
        let slot = match self.peers.admit(peer, &self.context.limits) {
            Ok(slot) => slot,
            Err(limit) => return Err((stream, Refusal::Peer { limit })),
        };
        let mut connections = self.connections.lock_recover();
        // A task that panicked or was aborted has dropped its socket; nothing is left to report.
        while connections.try_join_next().is_some() {}
        if connections.len() >= self.context.limits.connections {
            // The guard goes first, as it was taken last: the peer lock is never taken under it.
            return Err((stream, Refusal::Total));
        }
        let address = peer.to_canonical();
        let context = ConnectionContext {
            peer: address,
            body_peer: (!address.is_loopback()).then_some(address),
            ..self.context.clone()
        };
        connections.spawn(serve_connection(stream, context, slot));
        Ok(())
    }
    /// Answers a connection over a cap with a 503 and closes it, without reading its request.
    async fn refuse(&self, stream: TcpStream, why: Refusal) {
        let limits = &self.context.limits;
        let (kind, held, who) = match why {
            Refusal::Total => ("open", limits.connections, "the gateway"),
            Refusal::Peer { limit } => ("open from its address", limit, "a client"),
        };
        // Noted before the answer is written, so whoever sees the answer finds the note.
        self.context.notices.report(
            EventKind::GatewayConnectionRefused,
            EventSeverity::Warn,
            format!(
                "refused a connection to public inference port {}: {who} may have {held} {kind}",
                self.context.public
            ),
        );
        // One small write to a socket just accepted; one that is not writable is not waited for.
        // best effort: a client that is gone needs no answer
        let _ = tokio::time::timeout(REFUSAL_WRITE_TIMEOUT, async {
            stream.writable().await?;
            stream.try_write(&raw_reply::over_capacity(
                CAPACITY_RETRY_AFTER_SECS,
                why.code(),
                why.message(),
            ))
        })
        .await;
    }
}

/// A source of inbound connections. The seam lets a test inject accept errors.
trait Accept {
    async fn accept(&mut self) -> io::Result<(TcpStream, SocketAddr)>;
}
impl Accept for tokio::net::TcpListener {
    async fn accept(&mut self) -> io::Result<(TcpStream, SocketAddr)> {
        tokio::net::TcpListener::accept(self).await
    }
}

/// Accepts connections until the task is aborted. An accept error never ends the loop: the
/// public inference port must keep serving through a descriptor shortage or a reset client.
async fn accept_loop<A: Accept>(mut listener: A, env: AcceptEnv) {
    let mut backoff = Backoff::new();
    let mut throttle = ReportThrottle::new(ACCEPT_REPORT_INTERVAL);
    loop {
        match listener.accept().await {
            Ok((stream, peer)) => {
                backoff.reset();
                if let Err((refused, why)) = env.spawn_connection(stream, peer.ip()) {
                    env.refuse(refused, why).await;
                }
            }
            Err(error) => absorb_accept_error(&env, &mut backoff, &mut throttle, &error).await,
        }
    }
}
/// Reports an accept failure (rate-limited) and waits out its back-off.
async fn absorb_accept_error(
    env: &AcceptEnv,
    backoff: &mut Backoff,
    throttle: &mut ReportThrottle<FailureKind>,
    error: &io::Error,
) {
    let delay = backoff.after(error);
    if throttle.admit(FailureKind::of(error), Instant::now()) {
        report_accept_error(env, error, delay);
    }
    if let Some(delay) = delay {
        tokio::time::sleep(delay).await;
    }
}
fn report_accept_error(env: &AcceptEnv, error: &io::Error, delay: Option<Duration>) {
    let port = env.context.public;
    let (severity, retry) = match delay {
        None => (EventSeverity::Info, "retrying at once".to_string()),
        Some(delay) => (
            EventSeverity::Warn,
            format!("retrying in {} ms", delay.as_millis()),
        ),
    };
    record_gateway_event(
        &env.events,
        EventKind::GatewayAcceptError,
        severity,
        format!("accept on public inference port {port} failed: {error}; {retry}"),
    );
}

/// Serves one client until it is done with the gateway or the gateway with it. `_slot` is the
/// connection's place among its address's, kept for as long as it runs.
async fn serve_connection(stream: TcpStream, context: ConnectionContext, _slot: PeerSlot) {
    let head_timeout = context.limits.head_timeout;
    let stall_timeout = context.limits.response_stall_timeout;
    let owed = Owed::new();
    let socket = ClientSocket::new(stream, owed.clone(), stall_timeout);
    let service = hyper::service::service_fn(move |req| handle(req, context.clone(), owed.clone()));
    // best effort: a client that hangs up mid-request ends only its own connection
    let _ = hyper::server::conn::http1::Builder::new()
        // hyper applies a head timeout only when it has a timer to run it with.
        .timer(TokioTimer::new())
        .header_read_timeout(head_timeout)
        .serve_connection(TokioIo::new(socket), service)
        .await;
}

/// The answer to one request: whatever `serve` made of it, or none at all when the client left.
async fn handle(
    req: Request<Incoming>,
    context: ConnectionContext,
    owed: Owed,
) -> Result<Response<ProxyBody>, ClientGone> {
    owed.owe();
    let client = paused_load::client_of(req.headers());
    match serve(req, &context).await {
        Ok(response) => Ok(response),
        Err(GatewayError::ClientDisconnected) => {
            context.notices.report(
                EventKind::GatewayClientDisconnected,
                EventSeverity::Info,
                format!(
                    "a client of public inference port {} closed its connection during an upload",
                    context.public
                ),
            );
            Err(ClientGone)
        }
        Err(error) => {
            if let Some(message) = body::budget_notice(&error, &context) {
                context.notices.report(
                    EventKind::GatewayBodyBudgetFull,
                    EventSeverity::Warn,
                    message,
                );
            }
            paused_load::note(&error, client, &context);
            Ok(error_reply(&error, &context.admission))
        }
    }
}
async fn serve(
    req: Request<Incoming>,
    context: &ConnectionContext,
) -> Result<Response<ProxyBody>, GatewayError> {
    let admission = &context.admission;
    // The head check (R-8): before the body is read, so a peer the port
    // will not serve never charges the budget, queues, or dials the backend.
    if let Err(refusal) = context.auth.check(req.headers(), &context.bound_host) {
        context.notices.report(
            refusal.event(),
            refusal.severity(),
            refusal.message(context.public, context.peer),
        );
        return Err(refusal.into());
    }
    let path = req.uri().path().to_owned();
    classify(req.method(), &path, admission)?;
    body::refuse_declared(req.body(), context.limits.body_bytes)?;
    // The port's own routes, decided before anything is routed, with no body read: its list, and
    // everything strictly below it (`model_list`).
    if let Some(response) = model_list::own_route(req.method(), &path, context).await {
        return Ok(response);
    }
    if is_inference(req.method().as_str(), &path) {
        // A request that admission is certain to turn away is not worth receiving first,
        // fence of an in-flight switch excepted (`switching`).
        if let Some(refusal) = switching::refuse_at_the_head(context, admission) {
            return Err(refusal.into());
        }
    } else if let Some(response) =
        unloaded_reply(req.method(), &path, admission).or_else(|| unavailable_reply(admission))
    {
        return Ok(response);
    }
    let (parts, incoming) = req.into_parts();
    // The whole body is in before the request asks the model for anything: a client that stalls
    // holds a connection and no more, and its place in the budget lasts to the backend.
    let (bytes, reservation) = body::read_body(
        incoming,
        &context.limits,
        &context.budget,
        context.body_peer,
    )
    .await?;
    deliver(parts, bytes, reservation, context).await
}
/// The request after its body is in: the route, the switch it asked for, the admission, the gate's
/// turn, the ledger's place, the host's preparation of its conversation, and the forward. The route
/// comes first, the switch before the ticket, and the ticket's turn before the place.
async fn deliver(
    mut parts: hyper::http::request::Parts,
    mut bytes: Bytes,
    mut reservation: Reservation,
    context: &ConnectionContext,
) -> Result<Response<ProxyBody>, GatewayError> {
    let routed = match routing::route(context, &parts, &bytes, &mut reservation).await? {
        Served::Forwarded(routed) => routed,
        Served::Answered(response) => return Ok(response),
    };
    let resized = routed.body.len() != bytes.len();
    bytes = routed.body;
    if resized {
        routing::keep_length(&mut parts, &bytes);
    }
    // The launch the switch made moved the epoch on purpose; the landing checks the pair it
    // switched to, and a launch that ended before it was ready is this switch failing.
    if let Some(target) = &routed.switch {
        switch_landing::switch(context, target, routed.name.as_deref()).await?;
    }
    let (mut permit, meter) =
        counters::admit_metered(context, &parts, routed.epoch, routed.name.as_deref())?;
    // The gate's turn, then the ledger's place; the place is this future's guard and
    // both it and the ticket end at the backend's upstream EOF (R-9).
    routing::take_turn(permit.as_mut(), context)
        .await
        .map_err(|error| switch_landing::after_wait(context, routed.switch.as_ref(), error))?;
    let slot = routing::claim(context, permit.as_ref(), routed.demand).await?;
    let bytes =
        pinning::write(context, slot.as_ref(), &bytes, &mut parts, &mut reservation).await?;
    let completion = match permit.as_ref() {
        Some(permit) => {
            routing::prepare_context(permit, context, &parts, &bytes, &reservation).await?
        }
        None => None,
    };
    let request =
        forward::backend_request(parts, Held::new(bytes, Some(reservation)), &context.auth)?;
    forward::proxy(
        request,
        Forward {
            port: context
                .admission
                .backend_port(context.public)
                .unwrap_or(context.private),
            permit,
            slot,
            completion,
            expectation: routed.expectation,
            meter,
        },
    )
    .await
}
#[cfg(all(test, unix))]
mod accept_tests;
#[cfg(all(test, unix))]
mod archived_tests;
#[cfg(all(test, unix))]
mod auth_tests;
#[cfg(all(test, unix))]
mod core_tests;
#[cfg(all(test, unix))]
mod counters_tests;
#[cfg(test)]
mod counters_unit_tests;
#[cfg(all(test, unix))]
mod failure_tests;
#[cfg(all(test, unix))]
mod hardening_tests;
#[cfg(all(test, unix))]
mod identity_tests;
#[cfg(all(test, unix))]
mod limits_tests;
#[cfg(all(test, unix))]
mod listen_tests;
#[cfg(all(test, unix))]
mod role_usage_tests;
#[cfg(test)]
mod role_usage_unit_tests;
#[cfg(all(test, unix))]
mod routing_fixed_tests;
#[cfg(all(test, unix))]
mod routing_loaded_tests;
#[cfg(all(test, unix))]
mod routing_tests;
#[cfg(all(test, unix))]
mod sample_client_tests;
#[cfg(all(test, unix))]
mod slot_tests;
#[cfg(all(test, unix))]
mod switch_limit_tests;
#[cfg(all(test, unix))]
mod switch_tests;
