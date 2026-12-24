//! The gateway's own logic, tested from the module that holds it: the port a launch behind the
//! gateway lives on, what counts as an inference request, what the host is asked for and when,
//! and the requests that run end to end over a real listener, including the one that rebinds the
//! public port while a client is reading its answer.
//!
//! It is also where the gateway fixtures live: `gateway_fixture` runs the accept loop over a
//! `Supervisor` and `host_fixture` over a `FakeHost`, and `accept_tests`, `failure_tests`,
//! `hardening_tests` and `limits_tests` build on both.

use super::forward::proxy;
use super::routing::Expectation;
use super::*;
use crate::backend_kind::BackendKind;
use crate::backends::builds::EngineBuilds;
use crate::control_error::Cause;
use crate::conversation_cache::RequestContext;
use crate::hibernation::AdmissionError;
use crate::inference_gateway::limits::POLL_INTERVAL;
use crate::launch::LaunchCommand;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::protocol::routing::RoutingView;
use crate::supervisor::Supervisor;
use crate::testkit::{Bound, PATIENCE, serve_once, wait_until};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The plan of a launch that is not in any catalog, as a start makes it.
fn plan_of(command: &LaunchCommand) -> LaunchPlan {
    let config =
        crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    LaunchPlan::from_built(
        &config,
        &EngineBuilds::static_only(),
        command.clone(),
        LaunchRole::Primary,
    )
}

/// The command a launch behind the gateway spawns with: the physical stage of its plan.
fn physical_command(logical: &LaunchCommand, port: Port) -> LaunchCommand {
    plan_of(logical).physical(port).command().clone()
}

/// The host the gateway publishes a launch with these arguments on.
fn public_host(args: &[String]) -> String {
    let command = LaunchCommand {
        program: "/bin/false".into(),
        args: args.to_vec(),
        env: vec![],
        model_key: "fixture".into(),
        port: Port::from(8081),
        backend: BackendKind::LlamaCpp,
        backend_label: "fixture".into(),
    };
    plan_of(&command).facts().listen.public_host.clone()
}
#[test]
fn the_shared_test_port_allocator_maps_backend_ports_like_production() {
    for public in [1, 8081, 18089, 21563, 22000, 31999, 32768, 65535] {
        assert_eq!(
            Port::from(crate::test_ports::backend_port(public)),
            private_port(Port::from(public)).unwrap()
        );
    }
}

#[test]
fn private_bind_is_stable_distinct_and_keeps_logical_cache_identity() {
    for public in [1, 8081, 18089, 65535] {
        let private = private_port(Port::from(public)).unwrap();
        assert_ne!(private, Port::from(public));
        assert_eq!(private_port(Port::from(public)).unwrap(), private);
        let logical = LaunchCommand {
            program: "/bin/false".into(),
            args: vec![
                "--host".into(),
                "127.0.0.1".into(),
                "--port".into(),
                public.to_string(),
            ],
            env: vec![],
            model_key: "fixture".into(),
            port: Port::from(public),
            backend: BackendKind::Strata,
            backend_label: "fixture".into(),
        };
        let identity = crate::identity::fingerprint(&logical.args);
        let physical = physical_command(&logical, private);
        assert_eq!(crate::identity::fingerprint(&logical.args), identity);
        assert_eq!(physical.args.last().unwrap(), &private.to_string());
        assert_eq!(logical.port, Port::from(public));
    }
}
#[test]
fn discovery_never_counts_as_inference_but_all_generation_dialects_do() {
    for path in [
        "/health",
        "/props",
        "/v1/models",
        "/metrics",
        "/status",
        "/slots",
        "/settings",
    ] {
        assert!(!is_inference("GET", path));
    }
    for path in [
        "/v1/chat/completions",
        "/v1/messages?beta=true",
        "/v1/responses",
        "/completion",
        "/v1/completions",
        "/v1/embeddings",
        "/rerank",
        "/infill",
    ] {
        assert!(is_inference("POST", path), "{path}");
    }
}
pub(super) fn state_fixture(port: Port) -> (Hibernation, Arc<Mutex<Duration>>) {
    state_holding(port, "fixture", None)
}

/// The fixture's gate, holding the model `key` in the mode `mode`. A test whose published view
/// names a loaded model needs the gate to run **that** model, in the mode its row states: the
/// pre-switch peek of `switching` reads the pair the request carries against the gate's own state,
/// and a fixture whose gate names a model no view resolves never lets a test of that peek fail.
/// `mode` is the mode of the launch the gate remembers — the pair, not the model alone,
/// is what the endpoint answers for.
pub(super) fn state_holding(
    port: Port,
    key: &str,
    mode: Option<&str>,
) -> (Hibernation, Arc<Mutex<Duration>>) {
    let clock = Arc::new(Mutex::new(Duration::ZERO));
    let read = clock.clone();
    let admission = Hibernation::with_clock(
        crate::hibernation_policy::HibernationPolicy {
            enabled: true,
            ..Default::default()
        },
        Arc::new(move || *read.lock_recover()),
    );
    admission.loaded(crate::hibernation::RememberedTarget {
        command: LaunchCommand {
            program: "/bin/false".into(),
            args: vec![],
            env: vec![],
            model_key: key.into(),
            port,
            backend: BackendKind::NInfer,
            backend_label: "fixture".into(),
        },
        preset: "exact".into(),
        mode: mode.map(str::to_owned),
        public_port: port,
        restore_mode: crate::hibernation::RestoreMode::ColdReload,
    });
    (admission, clock)
}
/// Puts the loaded fixture to sleep: idle long enough, and its capture finished.
pub(super) fn make_sleeping(state: &Hibernation, clock: &Mutex<Duration>) {
    *clock.lock_recover() = Duration::from_secs(1000);
    state.reserve_sleep().unwrap();
    state.finish_capture();
}
pub(super) fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
/// The head (request line and headers) and the body of the request on `stream`.
pub(super) fn read_request(stream: &mut std::net::TcpStream) -> (String, Vec<u8>) {
    crate::testkit::read_head_and_body(&mut std::io::BufReader::new(stream))
}
#[test]
fn sse_permit_survives_upstream_eof_until_downstream_end_and_a_cancel_closes_the_backend() {
    use std::io::Write;
    for cancel in [false, true] {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (release, released) = std::sync::mpsc::channel();
        let backend = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let _ = read_request(&mut stream);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n9\r\ndata: x\n\n\r\n").unwrap();
            stream.flush().unwrap();
            if cancel {
                // The backend learns of the client that left by the close of its connection.
                let read = std::io::Read::read(&mut stream, &mut [0_u8; 1]);
                assert!(
                    matches!(&read, Ok(0))
                        || matches!(&read, Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset),
                    "{read:?}"
                );
                return;
            }
            released.recv_timeout(Duration::from_secs(3)).unwrap();
            stream.write_all(b"0\r\n\r\n").unwrap();
        });
        let (state, clock) = state_fixture(Port::from(port));
        let no_admitted_requests = || state.snapshot()["admitted_requests"] == 0;
        let mut permit = state.admit(Port::from(port)).unwrap();
        permit.try_start().unwrap().unwrap();
        let rt = runtime();
        let response = rt
            .block_on(proxy(
                Request::post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
                    .body(Held::new(Bytes::new(), None))
                    .unwrap(),
                Forward {
                    port: Port::from(port),
                    permit: Some(permit),
                    slot: None,
                    completion: None,
                    expectation: None,
                    meter: None,
                },
            ))
            .unwrap();
        let mut body = response.into_body();
        let frame = rt.block_on(body.frame()).unwrap().unwrap();
        assert_eq!(frame.data_ref().unwrap(), b"data: x\n\n".as_slice());
        *clock.lock_recover() = Duration::from_secs(1000);
        if cancel {
            drop(body);
        } else {
            release.send(()).unwrap();
            backend.join().unwrap();
            // negative assertion: bounded observation window
            std::thread::sleep(Duration::from_millis(30));
            assert_eq!(state.snapshot()["admitted_requests"], 1);
            assert!(state.reserve_sleep().is_none());
            rt.block_on(body.collect()).unwrap();
            wait_until("the stream to finish", PATIENCE, no_admitted_requests);
            continue;
        }
        backend.join().unwrap();
        wait_until(
            "the cancelled stream to give its place back",
            PATIENCE,
            no_admitted_requests,
        );
        assert!(
            state.snapshot()["blocked_reason"].is_null(),
            "a cancelled answer blocks no automatic unload"
        );
    }
}
#[test]
fn truncated_response_blocks_idle_even_after_client_body_is_gone() {
    // The response promises 20 body bytes and sends one.
    let backend = serve_once(vec![
        b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\nx".to_vec(),
    ]);
    let port = backend.port;
    let (state, clock) = state_fixture(Port::from(port));
    let mut permit = state.admit(Port::from(port)).unwrap();
    permit.try_start().unwrap().unwrap();
    let rt = runtime();
    let response = rt
        .block_on(proxy(
            Request::post(format!("http://127.0.0.1:{port}/completion"))
                .body(Held::new(Bytes::new(), None))
                .unwrap(),
            Forward {
                port: Port::from(port),
                permit: Some(permit),
                slot: None,
                completion: None,
                expectation: None,
                meter: None,
            },
        ))
        .unwrap();
    assert!(rt.block_on(response.into_body().collect()).is_err());
    drop(backend);
    wait_until(
        "the truncated response to release admission",
        PATIENCE,
        || state.snapshot()["admitted_requests"] == 0,
    );
    *clock.lock_recover() = Duration::from_secs(1000);
    assert!(state.reserve_sleep().is_none());
    assert!(
        state.snapshot()["blocked_reason"]
            .as_str()
            .unwrap()
            .contains("transport error")
    );
}

/// The verified path keeps the stream lease: an answer that ends in the middle of the body its own
/// `Content-Length` promised is a transport error, the request's place on the model is made
/// uncertain by it, and the idle policy cannot put the model to sleep under it. The answer is read
/// whole because the gateway routed the request and expects an id from it, which is the path of
/// almost every non-stream request, and the rule the streaming relay pins holds on it too.
#[test]
fn a_truncated_verified_answer_blocks_idle() {
    // JSON of a declared length, with the body stopping short of it.
    let backend = serve_once(vec![
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 80\r\n\r\n{\"id\":\"c1\",\"model\":\"served-fixture\","
            .to_vec(),
    ]);
    let port = backend.port;
    let (state, clock) = state_fixture(Port::from(port));
    let events = Arc::new(Mutex::new(EventLog::new(100)));
    let notices = Arc::new(Notices::new(events));
    let mut permit = state.admit(Port::from(port)).unwrap();
    permit.try_start().unwrap().unwrap();
    let rt = runtime();

    let error = rt
        .block_on(proxy(
            Request::post(format!("http://127.0.0.1:{port}/completion"))
                .body(Held::new(Bytes::new(), None))
                .unwrap(),
            Forward {
                port: Port::from(port),
                permit: Some(permit),
                slot: None,
                completion: None,
                expectation: Some(Expectation::routed_as("served-fixture", &notices)),
                meter: None,
            },
        ))
        .expect_err("an answer that ends in the middle of its declared body is not an answer");

    assert!(
        matches!(
            error,
            GatewayError::BackendClosed | GatewayError::BackendRequest(_)
        ),
        "{error:?}"
    );
    drop(backend);
    wait_until(
        "the truncated answer to release admission",
        PATIENCE,
        || state.snapshot()["admitted_requests"] == 0,
    );
    *clock.lock_recover() = Duration::from_secs(1000);
    assert!(
        state.reserve_sleep().is_none(),
        "an answer that ended mid-body leaves what the model was doing unknown"
    );
    assert!(
        state.snapshot()["blocked_reason"]
            .as_str()
            .unwrap()
            .contains("transport error"),
        "{}",
        state.snapshot()
    );
}

pub(super) type GatewayFixture = (
    Arc<Mutex<Supervisor>>,
    Arc<GatewayPorts>,
    Hibernation,
    Arc<Mutex<Duration>>,
    Port,
    Port,
);
pub(super) fn gateway_fixture() -> GatewayFixture {
    gateway_fixture_claimed(Auth::open())
}
/// The gateway over the pair the pool claims: the public port, and the backend port derived from
/// it, both marked and both in a slice this process holds. It stays on the pool because the tests
/// of this fixture bind the backend port themselves: that number is settled by the public one at
/// the draw, and a public port the kernel chose puts the derived one in the ephemeral range,
/// where a parallel test's outgoing connection is its rival. Both numbers are marked for the rest
/// of the process, so a test that closes its listener and binds the port again keeps the number
/// across the moment between the two binds. That is the whole guarantee: a process that ignores
/// the pool can take the number, and a listener inherited across a `fork` by a parallel test of
/// this process holds its port whatever its number is, so the recorded fork cause of the rebind
/// flake is not proven fixed here.
fn gateway_fixture_claimed(auth: Arc<Auth>) -> GatewayFixture {
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    gateway_fixture_over(public, auth, move |gateway| gateway.ensure(public))
}
/// The gateway over `bound`: the public port the kernel chose and bound, handed to
/// `GatewayPorts::serve_on` already standing, and the backend port derived from that number,
/// which the answer of the hand-over names. No port of this fixture is named before it is bound,
/// and the pool is asked for nothing: no other process on the host — another worktree, a sandboxed
/// lane with its own `/tmp`, a test of this binary that draws from the pool — can be handed the
/// number it listens on.
fn gateway_fixture_on(bound: Bound, auth: Arc<Auth>) -> GatewayFixture {
    let (public, host) = (bound.port(), bound.host().to_owned());
    gateway_fixture_over(public, auth, move |gateway| {
        gateway.serve_on(bound.into_listener(), &host, public)
    })
}
/// The claimed pair with the head policy of a token ([`FIXTURE_TOKEN`]): the tests that use it
/// rebind the port to an address that is not a loopback one, and such a port is published only
/// with a token. The pair is the pool's claimed one, because the port is bound, closed
/// and bound **again**, and the number of the second bind is the one that must be this test's
/// own.
pub(super) fn claimed_token_gateway_fixture() -> GatewayFixture {
    gateway_fixture_claimed(Auth::token(
        GatewayToken::new(FIXTURE_TOKEN.into()),
        Vec::new(),
    ))
}
/// The bearer value of [`claimed_token_gateway_fixture`].
pub(super) const FIXTURE_TOKEN: &str = "synthetic-gateway-token";
/// The point of the bound fixture: the gateway stands on the very listener the kernel bound. The
/// number `Bound` named is the number the fixture serves on, a request on it is answered, and
/// the number stays occupied for the life of the gateway — a second bind of it is refused, which
/// is what no pool draw (a number checked free once and bound later) could promise. The fixture
/// reads no process-global state: nothing here depends on what a parallel test draws.
#[test]
fn a_bound_gateway_fixture_serves_on_the_number_the_kernel_chose() {
    let bound = Bound::bind();
    let named = bound.port();

    let (_owner, _gateway, state, clock, public, _private) =
        gateway_fixture_on(bound, Auth::open());
    make_sleeping(&state, &clock);
    let answer = health(public);

    assert_eq!(
        public, named,
        "the fixture serves on the number it was given"
    );
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let second = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, public.get()));
    assert_eq!(
        second.err().map(|error| error.kind()),
        Some(std::io::ErrorKind::AddrInUse),
        "the accept loop holds the number"
    );
}

/// `GET /health` on `public`, as the raw answer: the read ends at the close the request asks for,
/// so a missing listener is a refused connect, never a blocked read.
fn health(public: Port) -> String {
    use std::io::{Read, Write};
    let mut client = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, public.get())).unwrap();
    client.set_read_timeout(Some(PATIENCE)).unwrap();
    client
        .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut answer = String::new();
    client.read_to_string(&mut answer).unwrap();
    answer
}

/// The gateway over the public port `public` with the head policy `auth`, made listen by
/// `listen`, which answers the backend port it forwards to: the bound pair this fixture hands
/// its tests, whose sixth element is that port.
fn gateway_fixture_over(
    public: Port,
    auth: Arc<Auth>,
    listen: impl FnOnce(&GatewayPorts) -> Result<Port, ListenError>,
) -> GatewayFixture {
    let config =
        crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let (admission, clock) = state_fixture(public);
    let events = supervisor.lock_recover().event_log();
    let gateway = GatewayPorts::with_auth(
        &supervisor,
        events,
        admission.clone(),
        Limits::DEFAULT,
        auth,
    )
    .unwrap();
    let private = listen(&gateway).expect("the fixture gateway listens");
    (supervisor, gateway, admission, clock, public, private)
}

/// A host that records what the gateway asks of it instead of running a lifecycle. A wake
/// finishes at once: the remembered target is loaded again.
pub(super) struct FakeHost {
    admission: Hibernation,
    requests: Mutex<Vec<ContextRequest>>,
    prepared: Mutex<Option<ContextPrepared>>,
    prepare_failure: Mutex<Option<GatewayError>>,
    completed: Mutex<Vec<u64>>,
    woken: Mutex<Vec<String>>,
    wake_failure: Mutex<Option<GatewayError>>,
    refreshes: AtomicUsize,
    /// The views the next calls of `routing_view` hand out, in order.
    routes: Mutex<VecDeque<Arc<RoutingView>>>,
    route_calls: AtomicUsize,
    /// How many `routing_view` calls have come **back** from the gate a test parked: a list read
    /// answered while this is 0 is a read the parked host never held up.
    route_returns: AtomicUsize,
    /// The thread the last `routing_view` call ran on: a test proves it was not the caller's.
    route_on: Mutex<Option<std::thread::ThreadId>>,
    /// A view the host is asked for and does not answer until the test says so: the fixture of the
    /// refresh that must not land after a publish, and of the reader that must park at an `.await`
    /// and not with a lock in its hands.
    routing_gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    /// The switches the gateway asked this host for, in order.
    switches: Mutex<Vec<SwitchTarget>>,
    /// The mode of the launch this host installed, as the real host knows it (`Supervisor::
    /// current_mode`): `None` while the fixture's launch runs no mode. A switch that names a
    /// mode the launch is not in is no `Served` answer (R-7), so a test of a role's mode sees
    /// the one switch the pair costs.
    mode: Mutex<Option<String>>,
    /// The answer of the next `switch_to`, once: a host that refuses the switch **after** the
    /// flow has fenced the endpoint — the fence stands, and the flow's guard hands it back.
    switch_failure: Mutex<Option<GatewayError>>,
    /// The view a switch publishes, stamped with the epoch of the launch it installs.
    published_switch: Mutex<Option<RoutingView>>,
    /// How many times the gateway asked for a switch, including the attempts that were `Waiting`.
    switch_calls: AtomicUsize,
    /// A switch that leaves the launch `Loading` forever: the queue-timeout test's fixture.
    switch_stays_loading: AtomicBool,
    /// A switch that parks: the call stands at the channel until the test releases it, the
    /// fixture of the one attempt the other waiters join.
    switch_park: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    /// A switch whose named model fails after the stop and leaves the fallback serving:
    /// the key the port ends up answering for.
    switch_falls_to: Mutex<Option<String>>,
    /// A switch that answers `Waiting` for its next rounds, and installs nothing while they last:
    /// the shape of the real host finding an endpoint that is not its quiet fenced
    /// self. The flow's pause between the rounds is what a test counts these calls over.
    switch_waiting: AtomicUsize,
    /// A `prepare_context` that stands at the channel until the test says so: the request that is
    /// **running** and stood at the host's door, which is the drain's work.
    prepare_park: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    /// Makes every `prepare_context` confirm the endpoint's activity on the shared gate, the way
    /// `Supervisor::prepare_inference_context` does for a validated generation request.
    prepare_confirms: AtomicBool,
    /// Makes every `prepare_context` declare the endpoint's activity **unknown** on the shared
    /// gate, the way `Supervisor::prepare_inference_context` does for a request the archive cannot
    /// account for: the writer of a fenced state whose fact a take-over must not land.
    prepare_declares_unknown: AtomicBool,
}
impl FakeHost {
    pub(super) fn new(admission: Hibernation) -> Self {
        Self {
            admission,
            requests: Mutex::new(Vec::new()),
            prepared: Mutex::new(None),
            prepare_failure: Mutex::new(None),
            completed: Mutex::new(Vec::new()),
            woken: Mutex::new(Vec::new()),
            wake_failure: Mutex::new(None),
            refreshes: AtomicUsize::new(0),
            routes: Mutex::new(VecDeque::new()),
            route_calls: AtomicUsize::new(0),
            route_returns: AtomicUsize::new(0),
            route_on: Mutex::new(None),
            routing_gate: Mutex::new(None),
            switches: Mutex::new(Vec::new()),
            mode: Mutex::new(None),
            switch_failure: Mutex::new(None),
            published_switch: Mutex::new(None),
            switch_calls: AtomicUsize::new(0),
            switch_stays_loading: AtomicBool::new(false),
            switch_park: Mutex::new(None),
            switch_falls_to: Mutex::new(None),
            switch_waiting: AtomicUsize::new(0),
            prepare_park: Mutex::new(None),
            prepare_confirms: AtomicBool::new(false),
            prepare_declares_unknown: AtomicBool::new(false),
        }
    }
    /// The view the next call of `routing_view` hands out.
    pub(super) fn will_route(&self, view: Arc<RoutingView>) {
        self.routes.lock_recover().push_back(view);
    }
    /// How often the gateway asked this host for a routing view.
    pub(super) fn route_calls(&self) -> usize {
        self.route_calls.load(Ordering::SeqCst)
    }
    /// How often a request for a view has come back from the gate a test parked: 0 while the host
    /// is stood at the lifecycle lock, so a test that was answered with this at 0 was answered
    /// without waiting for the host.
    pub(super) fn route_returns(&self) -> usize {
        self.route_returns.load(Ordering::SeqCst)
    }
    /// The thread the last request for a view ran on, `None` while none has come.
    pub(super) fn route_thread(&self) -> Option<std::thread::ThreadId> {
        *self.route_on.lock_recover()
    }
    /// Makes the next request for a view wait until the returned sender is sent to or dropped:
    /// the test parks the refresh, publishes past it, and lets the parked call answer.
    pub(super) fn park_routing(&self) -> std::sync::mpsc::Sender<()> {
        let (sent, arrived) = std::sync::mpsc::channel();
        *self.routing_gate.lock_recover() = Some(arrived);
        sent
    }
    /// The view a switch publishes: what the port answers for afterwards. The switch stamps it
    /// with the epoch of the launch it installs, so the gateway's cache finds it current.
    pub(super) fn switch_publishes(&self, view: RoutingView) {
        *self.published_switch.lock_recover() = Some(view);
    }
    /// Says the launch this host runs is in the mode `mode`: the pair the fixture's gate remembers
    /// and the host's eye on its own launch (`Supervisor::current_mode`) stand for the same
    /// launch, so a test of the mode a role asked for starts from a host that agrees with its gate.
    pub(super) fn installs_mode(&self, mode: Option<&str>) {
        *self.mode.lock_recover() = mode.map(str::to_owned);
    }
    /// The next `switch_to` answers this failure once. The flow has fenced the endpoint when
    /// the host is asked (fence then drain): the refusal lands on the fenced endpoint,
    /// and the flow's guard hands the fence back — the test's "unfenced after refusal" check
    /// reads the real handback.
    pub(super) fn switch_refused_once(&self, failure: GatewayError) {
        *self.switch_failure.lock_recover() = Some(failure);
    }
    /// A switch that fences, loads, and then never marks the launch ready.
    pub(super) fn switch_never_ready(&self) {
        self.switch_stays_loading.store(true, Ordering::SeqCst);
    }
    /// The switches this host was asked for, in order.
    pub(super) fn switches(&self) -> Vec<SwitchTarget> {
        self.switches.lock_recover().clone()
    }
    /// How often the gateway asked for a switch, counting the `Waiting` attempts.
    pub(super) fn switch_calls(&self) -> usize {
        self.switch_calls.load(Ordering::SeqCst)
    }
    /// Makes the next `switch_to` stand at the channel until the returned sender is sent to or
    /// dropped: the test parks the one attempt on the host — the switch that lands mid-air —
    /// and the concurrent requests naming the same target must join it.
    pub(super) fn park_switch(&self) -> std::sync::mpsc::Sender<()> {
        let (sent, arrived) = std::sync::mpsc::channel();
        *self.switch_park.lock_recover() = Some(arrived);
        sent
    }
    /// A switch whose named model fails after the stop and leaves the fallback `serving`
    /// installed: the driven shape of `SwitchFellBack`.
    pub(super) fn switch_falls_back(&self, serving: &str) {
        *self.switch_falls_to.lock_recover() = Some(serving.to_owned());
    }
    /// Makes the next `rounds` switches answer `Waiting` and install nothing: the host
    /// found the endpoint not its quiet fenced self, so the attempt hands its fence back and asks
    /// again. A test of the pause between the rounds counts the calls a window leaves room for.
    pub(super) fn switch_waits_for(&self, rounds: usize) {
        self.switch_waiting.store(rounds, Ordering::SeqCst);
    }
    /// The epochs of the conversations this host was asked to complete, in order: the door a
    /// stream's archive goes through, and the one a permit that lost its authority never reaches.
    pub(super) fn completions(&self) -> Vec<u64> {
        self.completed.lock_recover().clone()
    }
    /// Makes the next `prepare_context` hand out a real conversation, prepared from `dir`: the
    /// shape of a host that has an archive to complete, so a test can watch the completion of an
    /// answered request reach it.
    pub(super) fn prepares_a_conversation(&self, dir: &std::path::Path) {
        *self.prepared.lock_recover() = Some(conversation(dir));
    }
    /// Makes the next `prepare_context` stand at the channel until the returned sender is sent to
    /// or dropped: the request that has its place on the model and is **at the host's door** — the
    /// state a routed switch's fence drains, and the one whose writer reaches the gate between the
    /// fence and the hand-back.
    pub(super) fn park_prepare(&self) -> std::sync::mpsc::Sender<()> {
        let (sent, arrived) = std::sync::mpsc::channel();
        *self.prepare_park.lock_recover() = Some(arrived);
        sent
    }
    /// How many requests this host was asked to prepare a context for.
    pub(super) fn prepare_calls(&self) -> usize {
        self.requests.lock_recover().len()
    }
    /// The bodies of the requests this host was asked to prepare, in the order it was asked:
    /// the shape the conversation cache's key is built from, which is what a slot pin rides.
    pub(super) fn request_bodies(&self) -> Vec<String> {
        self.requests
            .lock_recover()
            .iter()
            .map(|request| String::from_utf8_lossy(&request.body).into_owned())
            .collect()
    }
    /// Makes every `prepare_context` confirm the endpoint's activity on the shared gate, as the
    /// generation path of `Supervisor::prepare_inference_context` does: the writer of
    /// the fenced state a test is stood in front of.
    pub(super) fn confirms_activity_when_asked(&self) {
        self.prepare_confirms.store(true, Ordering::SeqCst);
    }
    /// Makes every `prepare_context` declare the endpoint's activity unknown on the shared gate, as
    /// the generation path of `Supervisor::prepare_inference_context` does for a request the
    /// archive cannot account for: the writer whose fact a take-over must drop.
    pub(super) fn declares_activity_unknown_when_asked(&self) {
        self.prepare_declares_unknown.store(true, Ordering::SeqCst);
    }

    /// The fixture's standing at the host's door, **inside** the room its tree was given: parked
    /// for a test that watches the request at the preparation, with the gate's activity facts
    /// written as the real generation path writes them. The real host stands
    /// here between the parse and the archive, with the tree's part of the counted peak standing.
    fn stand_at_the_door(&self) {
        let parked = self.prepare_park.lock_recover().take();
        if let Some(arrived) = parked {
            // best effort: a park the test threw away is a call that answers at once
            let _ = arrived.recv_timeout(PATIENCE);
        }
        if self.prepare_confirms.load(Ordering::SeqCst) {
            self.admission.confirm_known_activity();
        }
        if self.prepare_declares_unknown.load(Ordering::SeqCst) {
            self.admission.unknown_activity("request has no restart-safe native prompt identity; HTTP is forwarded, automatic warm hibernation is blocked until a validated generation request or explicit launch".into());
        }
    }
}

impl GatewayHost for FakeHost {
    /// The preparation of a conversation, as the real host's stands: the body is **counted**, and
    /// the room for the counted peak is taken **only when this host will build a tree** — the
    /// fixture's mirror of the launch and caching decision of
    /// `Supervisor::prepare_inference_context`, armed here by [`FakeHost::prepares_a_conversation`].
    /// A host that prepares no conversation charges nothing beside the body, parses
    /// nothing, and is never refused for a tree. No room is the same refusal the real host answers
    /// with — the 503 of a full budget, and this fixture, like the host, builds no tree and
    /// forwards nothing. A body the count refuses is answered like an unparseable body (C-N1):
    /// the host that will build a tree asks no room and prepares no conversation for it. The
    /// parts of a peak that is paid for are given back where the real host gives them back: the
    /// tree's with the preparation, and the identity's riding the answer, into the request's
    /// completion.
    fn prepare_context(&self, request: &ContextRequest) -> Result<ContextPrepared, GatewayError> {
        self.requests.lock_recover().push(request.clone());
        let counted = request.count();
        let will_build_a_tree = self.prepared.lock_recover().is_some();
        let mut room = if !will_build_a_tree {
            None
        } else {
            // A body the count refuses is answered as an unparseable body (C-N1): no room is
            // asked, and no conversation is prepared, as the real host answers it.
            let counted = match counted {
                Ok(counted) => counted,
                Err(_) => return Ok(ContextPrepared::nothing()),
            };
            Some(request.room(&counted)?)
        };
        self.stand_at_the_door();
        let failure = self.prepare_failure.lock_recover().take();
        if let Some(failure) = failure {
            return Err(failure);
        }
        let prepared = self
            .prepared
            .lock_recover()
            .take()
            .unwrap_or_else(ContextPrepared::nothing);
        let identity = room.as_mut().and_then(ParseRoom::completion);
        // The tree's room, and the archive's, leave with the preparation: the fixture keeps no
        // live context of its own.
        drop(room);
        Ok(prepared.with_identity(identity))
    }
    fn complete_context(&self, epoch: u64, _prepared: &ContextPrepared) {
        self.completed.lock_recover().push(epoch);
    }
    fn wake_hibernated(&self, target: RememberedTarget, epoch: u64) -> Result<(), GatewayError> {
        if !self.admission.is_epoch(epoch) {
            return Err(AdmissionError::AuthorityChangedWhileWaiting.into());
        }
        self.woken.lock_recover().push(target.command.model_key);
        let failure = self.wake_failure.lock_recover().take();
        if let Some(failure) = failure {
            return Err(failure);
        }
        self.admission.mark_ready();
        Ok(())
    }
    fn refresh_readiness(&self) {
        self.refreshes.fetch_add(1, Ordering::SeqCst);
    }
    fn routing_view(&self) -> Arc<RoutingView> {
        self.route_calls.fetch_add(1, Ordering::SeqCst);
        *self.route_on.lock_recover() = Some(std::thread::current().id());
        let gated = self.routing_gate.lock_recover().take();
        if let Some(arrived) = gated {
            // best effort: a gate the test threw away is a call that answers at once
            let _ = arrived.recv_timeout(PATIENCE);
        }
        self.route_returns.fetch_add(1, Ordering::SeqCst);
        self.routes
            .lock_recover()
            .pop_front()
            .unwrap_or_else(RoutingView::empty)
    }

    /// The host's switch, as the flow (fence then drain) reaches it: the fence is the
    /// gateway's, taken on the shared `Hibernation` on the async side, so this host installs
    /// what it is asked for — it fences nothing. A switch that lands moves the epoch, loads the
    /// named model, marks it ready, and publishes a view of the launch it installed. It records
    /// every `SwitchTarget` it was given, and it counts its calls, so a test can see that N
    /// waiters of one target cost one host call. The modes answer in this order: a parked
    /// call, `Waiting` for the rounds [`Self::switch_waits_for`] armed, then the
    /// once-only refusal, a target the port already serves, the fallback, and the launch. The
    /// `Waiting` rounds come **before** the refusal so a test can arm the shape of the attempt
    /// that is refused on a later round (N-m1).
    fn switch_to(&self, target: &SwitchTarget) -> Result<SwitchAnswer, GatewayError> {
        self.switch_calls.fetch_add(1, Ordering::SeqCst);
        self.switches.lock_recover().push(target.clone());
        let parked = self.switch_park.lock_recover().take();
        if let Some(arrived) = parked {
            // best effort: a park the test threw away is a call that answers at once
            let _ = arrived.recv_timeout(PATIENCE);
        }
        let waiting = self.switch_waiting.load(Ordering::SeqCst);
        if waiting > 0 {
            self.switch_waiting.store(waiting - 1, Ordering::SeqCst);
            return Ok(SwitchAnswer::Waiting);
        }
        let refusal = self.switch_failure.lock_recover().take();
        if let Some(failure) = refusal {
            return Err(failure);
        }
        if self.serves(target) {
            return Ok(SwitchAnswer::Served);
        }
        let fell_back = self.switch_falls_to.lock_recover().take();
        if let Some(serving) = fell_back {
            // BC-18, driven: the named model's launch fails after the stop and the fallback
            // starts. The fallback's `loading` consumes the flow's fence; the answer is the
            // host's refusal carrying model, cause and the serving key.
            self.admission.loading(self.target_named(&serving));
            self.admission.mark_ready();
            self.publish_switched();
            return Err(GatewayError::SwitchFellBack {
                model: target.model_key.clone(),
                cause: "the synthetic start failed".to_owned(),
                serving,
            });
        }
        self.admission.loading(self.target_of(target));
        if !self.switch_stays_loading.load(Ordering::SeqCst) {
            self.admission.mark_ready();
        }
        // The launch that landed runs in the mode the request carried (R-7): the host knows its
        // endpoint by that pair, as `Supervisor::current_mode` does.
        *self.mode.lock_recover() = target.mode.clone();
        self.publish_switched();
        Ok(SwitchAnswer::Switched)
    }
}

impl FakeHost {
    /// Whether this host already answers the endpoint for `target`'s model, mirroring the real
    /// `Supervisor::answers_for`: the launch that runs it, or the launch of it that is coming
    /// up. Another request made this switch, so this one is `Served` and switches nothing.
    fn serves(&self, target: &SwitchTarget) -> bool {
        let phase = self.admission.phase();
        if phase == crate::hibernation::Phase::Loaded {
            return self.matches_target(target);
        }
        matches!(
            phase,
            crate::hibernation::Phase::Loading | crate::hibernation::Phase::Waking
        ) && self.admission.blocked_reason().is_none()
            && self.matches_target(target)
    }
    fn matches_target(&self, target: &SwitchTarget) -> bool {
        let installed = self.mode.lock_recover().clone();
        self.admission.target().is_some_and(|remembered| {
            remembered.public_port == target.public
                && remembered.command.model_key == target.model_key
                // R-7: the mode a role asked for is part of the pair this endpoint answers for.
                && (target.mode.is_none() || installed == target.mode)
        })
    }
    /// Publish the view the switch installed, stamped with the epoch of the launch, so the
    /// gateway's cache finds it current.
    fn publish_switched(&self) {
        let published = self.published_switch.lock_recover().clone();
        if let Some(view) = published {
            let epoch = self.admission.epoch();
            self.will_route(Arc::new(RoutingView {
                epoch: Some(epoch),
                ..view
            }));
        }
    }
    /// A switch that lands in the fallback: the fixture's own target, retitled to `key`.
    fn target_named(&self, key: &str) -> crate::hibernation::RememberedTarget {
        let mut remembered = self
            .admission
            .target()
            .expect("the fixture's gate has a target to switch");
        remembered.command.model_key = key.to_owned();
        remembered
    }
    /// The launch a switch installs: the fixture's own target, retitled to the model the request
    /// named, in the mode the request carried. The mode rides the launch the fixture installs, as
    /// `install_primary` remembers the mode of the ask: the gate's pair is what the
    /// pre-switch peek and the dwell read.
    fn target_of(&self, target: &SwitchTarget) -> crate::hibernation::RememberedTarget {
        let mut remembered = self
            .admission
            .target()
            .expect("the fixture's gate has a target to switch");
        remembered.command.model_key = target.model_key.clone();
        remembered.mode = target.mode.clone();
        remembered.public_port = target.public;
        remembered
    }
}
pub(super) type HostFixture = (
    Arc<FakeHost>,
    Hibernation,
    Arc<Mutex<Duration>>,
    Port,
    Port,
    Arc<GatewayPorts>,
);
/// A gateway listening on a fresh public port, over a `FakeHost`.
pub(super) fn host_fixture() -> HostFixture {
    host_fixture_with(Limits::DEFAULT)
}
/// The same, applying `limits`: a test lowers one so that it can wait for its effect.
pub(super) fn host_fixture_with(limits: Limits) -> HostFixture {
    host_fixture_holding(limits, "fixture", None)
}

/// The same over a gate that runs the model `key` in the mode `mode`, and a host that knows its
/// launch by that pair: the tests whose view names `key` loaded get the fixture the daemon has,
/// where the pre-switch peek of `switching` can fire for the pair and must not fire for a mode
/// change of the same model.
pub(super) fn host_fixture_holding(limits: Limits, key: &str, mode: Option<&str>) -> HostFixture {
    // The claimed pair, kept on the pool: the tests of this fixture bind the backend port the
    // gateway derives from the public one (`backend_says_ok`, the scripted backends of
    // `failure_tests`), so that number has to be settled at the draw, in a slice this process
    // claims, and marked for the rest of its life.
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    let private = private_port(public).unwrap();
    let (admission, clock) = state_holding(public, key, mode);
    let host = Arc::new(FakeHost::new(admission.clone()));
    host.installs_mode(mode);
    let events = Arc::new(Mutex::new(EventLog::new(100)));
    let gateway = GatewayPorts::with_limits(&host, events, admission.clone(), limits).unwrap();
    gateway.ensure(public).expect("the fixture gateway listens");
    (host, admission, clock, public, private, gateway)
}
/// Answers one request on the backend port with `200 ok`.
pub(super) fn backend_says_ok(private: Port) -> std::thread::JoinHandle<()> {
    use std::io::Write;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = read_request(&mut stream);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
    })
}
/// POSTs `body` to `/completion` on the public port and returns the raw response.
pub(super) fn post_completion(public: Port, headers: &str, body: &str) -> String {
    use std::io::{Read, Write};
    let mut client = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, public.get())).unwrap();
    client.set_read_timeout(Some(PATIENCE)).unwrap();
    write!(
        client,
        "POST /completion HTTP/1.1\r\nHost: localhost\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    response
}
/// A launch and request context the way a host hands them out for a conversation.
pub(super) fn conversation(dir: &std::path::Path) -> ContextPrepared {
    let launch = crate::prompt_cache::prepare_conversations(
        crate::config::PromptCacheSettings {
            enabled: true,
            dir: dir.into(),
            timeout: Duration::from_secs(2),
            max_entries: 1,
            max_bytes: 64 * 1024,
        },
        &crate::testkit::plan_of(&LaunchCommand {
            program: "/missing/native".into(),
            // One slot: a llama.cpp launch without `-np` runs four.
            args: vec!["--parallel".into(), "1".into()],
            env: vec![],
            model_key: "fixture".into(),
            port: Port::from(1),
            backend: BackendKind::LlamaCpp,
            backend_label: "fixture".into(),
        }),
    );
    let context = RequestContext::from_request(
        "/v1/chat/completions",
        Some("conv-7"),
        br#"{"messages":[{"role":"user","content":"hi"}]}"#,
    )
    .unwrap();
    // The identity is shared with the archive's live context, as the real preparation hands it:
    // an answer that rides a completion is an `Arc`, not a second copy of the chain.
    ContextPrepared::of(launch, std::sync::Arc::new(context))
}
#[test]
fn gateway_prepares_context_through_the_host_trait() {
    let (host, state, _clock, public, private, _gateway) = host_fixture();
    let backend = backend_says_ok(private);
    let temp = crate::testkit::TempDir::new("gateway-host");
    *host.prepared.lock_recover() = Some(conversation(temp.path()));

    let response = post_completion(
        public,
        "x-inference-brain-conversation-id: conv-7\r\n",
        r#"{"prompt":"hi"}"#,
    );

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.ends_with("ok"), "{response}");
    backend.join().unwrap();
    let requests = host.requests.lock_recover().clone();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(requests[0].path, "/completion");
    assert_eq!(requests[0].conversation_id.as_deref(), Some("conv-7"));
    assert_eq!(requests[0].body.as_ref(), br#"{"prompt":"hi"}"#);
    assert!(requests[0].is_current());
    // The host prepared a conversation, so the drained response completes it, once, for the
    // epoch it was admitted under.
    wait_until("the completion to reach the host", PATIENCE, || {
        host.completed.lock_recover().len() == 1
    });
    assert_eq!(*host.completed.lock_recover(), [requests[0].epoch]);
    wait_until("the request to release admission", PATIENCE, || {
        state.snapshot()["admitted_requests"] == 0
    });
    // A request the host prepared nothing for has nothing to complete.
    let backend = backend_says_ok(private);
    assert!(post_completion(public, "", "{}").starts_with("HTTP/1.1 200"));
    backend.join().unwrap();
    assert_eq!(host.requests.lock_recover().len(), 2);
    wait_until("the second request to release admission", PATIENCE, || {
        state.snapshot()["admitted_requests"] == 0
    });
    assert_eq!(host.completed.lock_recover().len(), 1);
}
#[test]
fn gateway_wakes_through_the_host_trait() {
    let (host, state, clock, public, private, _gateway) = host_fixture();
    let backend = backend_says_ok(private);
    make_sleeping(&state, &clock);

    let response = post_completion(public, "", "{}");

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    backend.join().unwrap();
    assert_eq!(*host.woken.lock_recover(), ["fixture"]);
    // One pass of the wait loop: the wake, one readiness refresh, then the request starts.
    assert_eq!(host.refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(state.phase(), crate::hibernation::Phase::Loaded);
}
#[test]
fn paused_model_loading_refuses_a_wake_until_resumed() {
    let (host, state, clock, public, private, _gateway) = host_fixture();
    make_sleeping(&state, &clock);
    state.set_model_loading_paused(true, None);

    let response = post_completion(public, "", "{}");

    assert!(response.starts_with("HTTP/1.1 503"), "{response}");
    assert!(
        response.contains(r#""code":"model_loading_paused""#),
        "{response}"
    );
    assert!(
        !response.to_ascii_lowercase().contains("retry-after:"),
        "{response}"
    );
    assert!(host.woken.lock_recover().is_empty());
    assert_eq!(state.phase(), crate::hibernation::Phase::Sleeping);
    assert_eq!(state.refused_load().map(|refused| refused.number), Some(1));

    state.set_model_loading_paused(false, None);
    let backend = backend_says_ok(private);
    let response = post_completion(public, "", "{}");

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    backend.join().unwrap();
    assert_eq!(*host.woken.lock_recover(), ["fixture"]);
}
#[test]
fn host_refusals_reach_the_client_with_their_own_status_and_text() {
    let (host, state, clock, public, _private, _gateway) = host_fixture();
    for (failure, status) in [
        (GatewayError::Conflict(Cause::message("busy")), "409"),
        (GatewayError::Unavailable(Cause::message("moved on")), "503"),
        (GatewayError::Internal(Cause::message("worker lost")), "500"),
    ] {
        let text = failure.to_string();
        *host.prepare_failure.lock_recover() = Some(failure);
        let response = post_completion(public, "", "{}");
        assert!(
            response.starts_with(&format!("HTTP/1.1 {status}")),
            "{response}"
        );
        assert!(
            response.contains(&format!(r#""message":"{text}""#)),
            "{response}"
        );
        wait_until("the refused request to release admission", PATIENCE, || {
            state.snapshot()["admitted_requests"] == 0
        });
    }
    make_sleeping(&state, &clock);
    *host.wake_failure.lock_recover() = Some(GatewayError::Conflict(Cause::message("no wake")));
    let response = post_completion(public, "", "{}");
    assert!(response.starts_with("HTTP/1.1 409"), "{response}");
    assert!(response.contains(r#""message":"no wake""#), "{response}");
}
#[test]
fn a_dropped_host_ends_requests_with_daemon_stopped() {
    let (host, state, _clock, public, _private, _gateway) = host_fixture();
    drop(host);
    let response = post_completion(public, "", "{}");
    assert!(response.starts_with("HTTP/1.1 503"), "{response}");
    assert!(
        response.contains(r#""message":"daemon stopped""#),
        "{response}"
    );
    wait_until("the request to release admission", PATIENCE, || {
        state.snapshot()["admitted_requests"] == 0
    });
}
/// Sends on drop, so a test can tell that a task's future was dropped.
struct Signal(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Signal {
    fn drop(&mut self) {
        if let Some(sender) = self.0.take() {
            // best effort: the test that wanted the signal may have ended already
            let _ = sender.send(());
        }
    }
}
#[test]
fn tracking_a_second_listener_for_a_port_aborts_the_first() {
    let (_host, _state, _clock, public, _private, gateway) = host_fixture();
    let (dropped, first_ended) = std::sync::mpsc::channel();
    // Built before the spawn, so the signal also fires when the task is aborted before its
    // first poll and its future is dropped unstarted.
    let signal = Signal(Some(dropped));
    let task = gateway.runtime.spawn(async move {
        let _signal = signal;
        std::future::pending::<()>().await;
    });
    let listener = |task| PublicListener {
        host: "127.0.0.1".into(),
        private: private_port(public).unwrap(),
        task,
    };
    gateway
        .listeners
        .lock_recover()
        .remove(&public)
        .unwrap()
        .task
        .abort();
    gateway.track(public, listener(task));

    gateway.track(public, listener(gateway.runtime.spawn(async {})));

    // The task of the replaced entry is gone when its future drops the signal.
    first_ended.recv_timeout(Duration::from_secs(3)).unwrap();
}
#[test]
fn admission_begins_with_the_whole_50k_upload_and_proxy_preserves_query_auth_body_and_error() {
    use std::io::{Read, Write};
    let (_owner, _gateway, state, clock, public, private) = gateway_fixture();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    // The rules this test pins are the whole upload admitted at its end, the query and the
    // `Authorization` value that reach the backend unchanged, and the backend's own error relayed.
    // The body is bytes of no content type at all: the port reads no name out of a body that is not
    // JSON, and forwards it as it came.
    let expected = vec![b'a'; 50_000];
    let body = expected.clone();
    let (seen_tx, seen) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    let backend = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let (headers, received) = read_request(&mut stream);
        assert!(headers.starts_with("POST /v1/chat/completions?check=exact HTTP/1.1"));
        assert!(
            headers
                .to_lowercase()
                .contains("authorization: bearer synthetic-fixture")
        );
        assert_eq!(received, body);
        seen_tx.send(()).unwrap();
        released.recv_timeout(PATIENCE).unwrap();
        stream.write_all(b"HTTP/1.1 422 Unprocessable Entity\r\nContent-Length: 16\r\nX-Fixture: intact\r\n\r\n{\"error\":\"bad\"}
").unwrap();
    });
    let mut client = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, public.get())).unwrap();
    client.set_read_timeout(Some(PATIENCE)).unwrap();
    write!(client,"POST /v1/chat/completions?check=exact HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer synthetic-fixture\r\nContent-Length: 50000\r\nConnection: close\r\n\r\n").unwrap();
    client.write_all(&expected[..10_000]).unwrap();
    client.flush().unwrap();
    // negative assertion: bounded observation window. The upload has begun and is not
    // finished, and a request that is still arriving is not one the model has to serve.
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(state.snapshot()["admitted_requests"], 0);
    client.write_all(&expected[10_000..]).unwrap();
    // The backend holds the complete request: the request has been admitted, and the model
    // is busy until the answer has been delivered.
    seen.recv_timeout(PATIENCE).unwrap();
    assert_eq!(state.snapshot()["admitted_requests"], 1);
    *clock.lock_recover() = Duration::from_secs(1000);
    assert!(state.reserve_sleep().is_none());
    release.send(()).unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 422"));
    assert!(response.to_lowercase().contains("x-fixture: intact"));
    assert!(response.contains("{\"error\":\"bad\"}"));
    backend.join().unwrap();
    wait_until("the upload to finish", PATIENCE, || {
        state.snapshot()["admitted_requests"] == 0
    });
}
#[test]
fn sleeping_discovery_is_reachable_without_wake_and_manual_stop_rejects_inference() {
    use std::io::{Read, Write};
    let (_owner, _gateway, state, clock, public, _) = gateway_fixture();
    *clock.lock_recover() = Duration::from_secs(1000);
    state.reserve_sleep().unwrap();
    assert!(state.finish_capture());
    for path in ["/health", "/v1/models"] {
        let mut client = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, public.get())).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        write!(
            client,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
        if path == "/health" {
            assert!(response.contains("\"ready\":false"));
            assert!(response.contains("\"can_wake\":true"));
        } else {
            // The list is the gateway's own rows, never the launch it remembers. Nobody has
            // published a view to this gateway, so the read waits its bounded moment for the
            // daemon's first publish and answers the catalog: the keys and ids of the
            // models, and nothing of the sleeping launch. The sleep stays a sleep.
            assert!(response.contains("\"object\":\"list\""), "{response}");
            assert!(
                response.contains("\"model_key\":\"llama-test\""),
                "the list is the daemon's catalog: {response}"
            );
            assert!(
                !response.contains("served-fixture"),
                "the port publishes no metadata of a launch it does not run: {response}"
            );
        }
        assert_eq!(state.phase(), crate::hibernation::Phase::Sleeping);
        assert_eq!(state.snapshot()["admitted_requests"], 0);
    }
    state.block(
        crate::hibernation::Phase::Stopped,
        crate::hibernation::BlockReason::Other("manual unload".into()),
        true,
    );
    let mut client = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, public.get())).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    client.write_all(b"POST /completion HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 503"));
    assert_eq!(state.phase(), crate::hibernation::Phase::Stopped);
}

#[test]
fn queue_timeout_does_not_revoke_a_healthy_active_stream() {
    let (state, _) = state_fixture(Port::from(8081));
    let owner = Arc::new(FakeHost::new(state.clone()));
    let mut target = state.target().unwrap();
    target.restore_mode = crate::hibernation::RestoreMode::NativeCache;
    state.retarget(target);
    let mut active = state.admit(Port::from(8081)).unwrap();
    assert!(active.try_start().unwrap().is_some());
    let mut queued = state.admit(Port::from(8081)).unwrap();
    let host: Weak<FakeHost> = Arc::downgrade(&owner);
    let host: Weak<dyn GatewayHost> = host;
    let result = runtime().block_on(routing::wait_for_turn(
        &mut queued,
        &host,
        Duration::from_millis(5),
        POLL_INTERVAL,
        &mut routing::WakeWatch::none(),
    ));
    let error = result.unwrap_err();
    assert!(matches!(error, GatewayError::QueueTimedOut), "{error:?}");
    assert_eq!(error.status(), 504);
    drop(queued);
    assert!(active.is_current());
    assert_eq!(state.phase(), crate::hibernation::Phase::Loaded);
    assert_eq!(state.snapshot()["running_requests"], 1);
}

#[test]
fn cancellation_during_prefill_headers_keeps_admission_until_upstream_finishes() {
    use std::io::Write;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (seen_tx, seen) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    let backend = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = read_request(&mut stream);
        seen_tx.send(()).unwrap();
        released.recv_timeout(Duration::from_secs(3)).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
    });
    let (state, clock) = state_fixture(Port::from(port));
    let mut permit = state.admit(Port::from(port)).unwrap();
    permit.try_start().unwrap().unwrap();
    let rt = runtime();
    let waiting = rt.spawn(proxy(
        Request::post("/completion")
            .header("host", "localhost")
            .body(Held::new(Bytes::new(), None))
            .unwrap(),
        Forward {
            port: Port::from(port),
            permit: Some(permit),
            slot: None,
            completion: None,
            expectation: None,
            meter: None,
        },
    ));
    seen.recv_timeout(Duration::from_secs(3)).unwrap();
    waiting.abort();
    *clock.lock_recover() = Duration::from_secs(1000);
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(state.snapshot()["admitted_requests"], 1);
    assert!(state.reserve_sleep().is_none());
    release.send(()).unwrap();
    backend.join().unwrap();
    wait_until(
        "the cancelled prefill to release admission",
        PATIENCE,
        || state.snapshot()["admitted_requests"] == 0,
    );
}
#[test]
fn stale_context_waiter_cannot_prepare_or_dispatch_into_replacement_generation() {
    use std::io::{Read, Write};
    let (owner, _gateway, state, _clock, public, private) = gateway_fixture();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    listener.set_nonblocking(true).unwrap();
    let supervisor_guard = owner.lock_recover();
    let client = std::thread::spawn(move || {
        let mut client = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, public.get())).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        client.write_all(b"POST /completion HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        response
    });
    wait_until("the stale-context request to run", PATIENCE, || {
        state.snapshot()["running_requests"] == 1
    });
    let mut replacement = state.target().unwrap();
    replacement.command.model_key = "replacement".into();
    state.loading(replacement);
    state.mark_ready();
    drop(supervisor_guard);
    assert!(client.join().unwrap().starts_with("HTTP/1.1 503"));
    assert!(listener.accept().is_err());
    assert_eq!(state.target().unwrap().command.model_key, "replacement");
    assert_eq!(state.phase(), crate::hibernation::Phase::Loaded);
    assert!(state.snapshot()["blocked_reason"].is_null());
}
#[test]
fn context_preparation_survives_a_poisoned_supervisor() {
    use std::io::{Read, Write};
    let (owner, _gateway, state, _clock, public, private) = gateway_fixture();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, private.get())).unwrap();
    let backend = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = read_request(&mut stream);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
    });
    crate::testkit::poison(&owner);
    assert!(owner.is_poisoned());

    let mut client = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, public.get())).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    client
        .write_all(b"POST /completion HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
        .unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.ends_with("ok"), "{response}");
    backend.join().unwrap();
    wait_until("the request to release admission", PATIENCE, || {
        state.snapshot()["admitted_requests"] == 0
    });
}
#[test]
fn all_five_backend_dialects_keep_program_arguments_and_loopback_private_bind() {
    for backend in [
        BackendKind::LlamaCpp,
        BackendKind::Strata,
        BackendKind::NInfer,
        BackendKind::Vllm,
        BackendKind::FreeToken,
    ] {
        let logical = LaunchCommand {
            program: "/synthetic/backend".into(),
            args: vec![
                "serve".into(),
                "model".into(),
                "--host=0.0.0.0".into(),
                "--port=8081".into(),
                "--host".into(),
                "localhost".into(),
                "--port".into(),
                "8082".into(),
                "--preserved".into(),
            ],
            env: vec![("FIXTURE".into(), "unchanged".into())],
            model_key: "fixture".into(),
            port: Port::from(8081),
            backend,
            backend_label: "fixture".into(),
        };
        let physical = physical_command(&logical, Port::from(18081));
        assert_eq!(physical.program, logical.program);
        assert_eq!(physical.env, logical.env);
        assert_eq!(
            physical.args,
            [
                "serve",
                "model",
                "--preserved",
                "--host",
                "127.0.0.1",
                "--port",
                "18081"
            ]
        );
        assert_eq!(physical.backend, backend);
        assert_eq!(logical.port, Port::from(8081));
    }
}
/// Whether binding failed because another socket holds the address, also when putting the
/// previous listener back failed for the same reason.
fn is_address_in_use(error: &ListenError) -> bool {
    match error {
        ListenError::PortInUse { .. } => true,
        ListenError::RestoreFailed { error, .. } => is_address_in_use(error),
        _ => false,
    }
}
#[test]
fn configured_public_host_rebind_preserves_established_http_connections() {
    use std::io::{BufRead, Read, Write};
    // The two ports of this test are pool ports, marked and claimed for the whole life of its
    // listeners: in the moment between closing the public listener and binding it again, neither
    // number is one the pool hands to another test of this process.
    let (_owner, gateway, state, clock, public, _) = claimed_token_gateway_fixture();
    *clock.lock_recover() = Duration::from_secs(1000);
    state.reserve_sleep().unwrap();
    state.finish_capture();
    let mut client = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, public.get())).unwrap();
    client.set_read_timeout(Some(PATIENCE)).unwrap();
    client
        .write_all(
            format!("GET /health HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {FIXTURE_TOKEN}\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
    let mut reader = std::io::BufReader::new(client);
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(!line.is_empty());
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse::<usize>().unwrap();
        }
    }
    assert!(length > 0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    assert!(String::from_utf8(body).unwrap().contains("\"ready\":false"));
    // The recorded cause of the flake: a process forked by another test of this one inherits a
    // copy of the listener that was just closed and holds the port until it execs, so the rebind
    // is asked for again for as long as that is the only thing in its way. Claiming the pair from
    // the pool does not remove that cause, and this test does not show it removed: a forked child
    // keeps the socket whatever its number is. The retry loop, unchanged, is what waits the child
    // out, and the flake is not closed for this test.
    wait_until(
        "the public port to be free to bind again",
        PATIENCE,
        || match gateway.ensure_host(public, "0.0.0.0") {
            Ok(_) => true,
            Err(error) if is_address_in_use(&error) => false,
            Err(error) => panic!("{error}"),
        },
    );
    assert_eq!(gateway.listeners.lock_recover()[&public].host, "0.0.0.0");
    reader
        .get_mut()
        .write_all(
            format!("GET /v1/models HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {FIXTURE_TOKEN}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
    let mut response = String::new();
    reader.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"));
    // The list the surviving connection reads is the gateway's own, not a backend's and
    // not the launch this port remembers: nobody published a view to this gateway, so the read
    // waits its bounded moment for the daemon's first publish and answers the catalog.
    // The connection that was established before the rebind is the point of the test.
    assert!(response.contains("\"object\":\"list\""), "{response}");
    assert!(
        response.contains("\"model_key\":\"llama-test\""),
        "the list is the daemon's catalog: {response}"
    );
    assert!(
        !response.contains("served-fixture"),
        "no metadata of a launch is published on the public port: {response}"
    );
    assert_eq!(public_host(&["--host=0.0.0.0".into()]), "0.0.0.0");
}

/// The test-only eyes on the gateway's leaves: the counters a fixture reads. They live with
/// the fixtures that read them — the gateway file keeps no test accessors of its own, and a
/// child module may take its parent's leaves (same crate, same tree).
#[cfg(all(test, unix))]
impl GatewayPorts {
    pub(super) fn body_bytes_held(&self) -> usize {
        self.budget.in_use()
    }
    pub(super) fn connection_count(&self) -> usize {
        self.connections.lock_recover().len()
    }
    /// What the slot ledger of `public` is holding: its capacity, the slots taken, and the line
    /// in front of them (`slots`).
    pub(super) fn slot_capacity(&self, public: Port) -> Option<usize> {
        self.slots.capacity(public)
    }
    pub(super) fn slot_running(&self, public: Port) -> usize {
        self.slots.running(public)
    }
    pub(super) fn slot_waiting(&self, public: Port) -> usize {
        self.slots.waiting(public)
    }
    pub(super) fn slot_taken(&self, public: Port) -> Vec<usize> {
        self.slots.taken(public)
    }
    /// The gate's tickets in the line, in the order the ledger grants from.
    pub(super) fn slot_line(&self, public: Port) -> Vec<u64> {
        self.slots.line(public)
    }
    /// The admitted count each switch fence found at its taking, and each attempt at its host
    /// call (`switching`).
    pub(super) fn switch_fences(&self) -> Vec<u64> {
        self.switch_fences.lock_recover().clone()
    }
    pub(super) fn switch_starts(&self) -> Vec<u64> {
        self.switch_starts.lock_recover().clone()
    }
}
