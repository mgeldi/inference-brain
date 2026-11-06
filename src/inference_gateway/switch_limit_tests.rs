//! R-M3-38: the global routed-switch rate limit beside the dwell and the backoff. A routed
//! request that would start a switch beyond `[settings].gateway_switch_max_per_minute` (default
//! 6, `0` is no limit) is answered 503 `switch_rate_limited` with `Retry-After` of the seconds
//! until the oldest switch in the window leaves it (at least 1), starts nothing and fences
//! nothing. Only switches that **actually start** count: a refusal, a dwell answer and a backoff
//! answer take no place from the window. The limiter is its own type (`switch_limit`), a sliding
//! window of switch-start instants over the whole gateway — not a clause of the fence.

use super::core_tests::{FakeHost, HostFixture, host_fixture_with, state_holding};
use super::failure_tests::body_of;
use super::hardening_tests::header_of;
use super::limits::Limits;
use super::routing_tests::{CREATED, alpha_row, answering, beta_row, json_answer, post};
use super::switch_tests::{stream_on_alpha, stream_then_switch};
use super::*;
use crate::control_error::Cause;
use crate::protocol::routing::{ModelRole, RoutingModel, RoutingView};
use crate::testkit::{Bound, PATIENCE, wait_until};

/// A catalog of four routable models, `loaded` the one the port answers for: the view the
/// limiter's tests route from, so a test can chain switches to targets the post-switch view
/// still has.
fn four_row_view(loaded: &str, version: u64) -> RoutingView {
    let row = |key: &str| match key {
        "alpha" => alpha_row(loaded == "alpha"),
        "beta" => beta_row(loaded == "beta"),
        "gamma" | "delta" => plain_row(key, loaded == key),
        _ => unreachable!("the fixture names four models"),
    };
    RoutingView {
        version,
        epoch: None,
        serving: Some(loaded.to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![row("alpha"), row("beta"), row("gamma"), row("delta")],
    }
}

/// A plain routable row: one slot, no aliases, no roles, no modes.
fn plain_row(key: &str, loaded: bool) -> RoutingModel {
    RoutingModel {
        key: key.to_owned(),
        aliases: vec![],
        served_model_id: format!("served-{key}"),
        roles: vec![ModelRole::named(&format!("role-{key}"))],
        modes: vec![],
        mode: None,
        context_window: 4096,
        parallel_slots: Some(1),
        slot_context: Some(4096),
        effective_slots: Some(1),
        slot_policy: None,
        pin: false,
        engine: crate::backend_kind::BackendKind::LlamaCpp,
        worker_pool_tag: false,
        loaded,
        is_default: false,
    }
}

/// The routed request for `key`.
fn request_for(key: &str) -> String {
    format!(r#"{{"model":"{key}","prompt":"hi"}}"#)
}

/// The answer of a backend serving the id `id`.
fn served_answer(id: &str) -> String {
    json_answer(&format!(
        r#"{{"id":"chatcmpl-1","object":"text_completion","model":"{id}","choices":[]}}"#
    ))
}

/// A gateway that knows the four-model catalog, `alpha` loaded, over a host whose switch
/// installs the model the request named; the switch rate limit is `max_per_minute`.
fn limited_fixture(max_per_minute: u64) -> HostFixture {
    let limits = Limits {
        switch_max_per_minute: max_per_minute,
        ..Limits::DEFAULT
    };
    let fixture = host_fixture_with(limits);
    let view = four_row_view("alpha", 1);
    fixture.5.publish_routing_view(Arc::new(RoutingView {
        epoch: Some(fixture.1.epoch()),
        ..view
    }));
    fixture
}

/// R-M3-38: with a limit of one switch a minute, the request that would start the second gets
/// 503 `switch_rate_limited`, a `Retry-After` of the seconds left (at least one), and the
/// endpoint is exactly as it was: no fence, no host call, no start.
#[test]
fn a_routed_switch_beyond_the_rate_limit_is_refused_with_retry_after() {
    let (host, _admission, _clock, public, private, gateway) = limited_fixture(1);
    host.switch_publishes(four_row_view("beta", 2));
    let (arrived, backend) = answering(private, &served_answer("served-beta"));

    let first = post(public, "/completion", &request_for("beta"));

    assert!(first.starts_with("HTTP/1.1 200"), "{first}");
    arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();
    assert_eq!(gateway.switch_starts().len(), 1, "the switch started");
    assert_eq!(gateway.switch_fences().len(), 1, "one fence for it");

    let second = post(public, "/completion", &request_for("gamma"));

    assert!(
        second.starts_with("HTTP/1.1 503"),
        "the window is full: {second}"
    );
    assert_eq!(body_of(&second)["error"]["code"], "switch_rate_limited");
    let retry = header_of(&second, "retry-after")
        .unwrap_or_default()
        .parse::<u32>()
        .unwrap_or(0);
    assert!(
        (1..=60).contains(&retry),
        "the hint names the window: {retry}"
    );
    assert_eq!(
        host.switch_calls(),
        1,
        "the refused request asked the host for nothing"
    );
    assert_eq!(
        gateway.switch_starts().len(),
        1,
        "a refused request takes no place in the window"
    );
    assert_eq!(
        gateway.switch_fences().len(),
        1,
        "the refusal fences nothing"
    );
}

/// R-M3-38: `0` is no limit — switches keep starting, the window never fills.
#[test]
fn a_zero_rate_limit_means_no_limit() {
    let (host, _admission, _clock, public, private, gateway) = limited_fixture(0);

    for (round, key) in ["beta", "gamma", "delta", "beta"].iter().enumerate() {
        host.switch_publishes(four_row_view(key, 2 + u64::try_from(round).unwrap()));
        let (arrived, backend) = answering(private, &served_answer(&format!("served-{key}")));

        let response = post(public, "/completion", &request_for(key));

        assert!(
            response.starts_with("HTTP/1.1 200"),
            "{key} switches with no limit: {response}"
        );
        arrived.recv_timeout(PATIENCE).unwrap();
        backend.join().unwrap();
    }

    assert_eq!(gateway.switch_starts().len(), 4, "every switch started");
}

/// The routed request for `key`, in a thread of its own: the test drives a second leader while
/// this one stands inside its attempt, and reads the answer from the channel.
fn ask(
    public: Port,
    key: &str,
) -> (
    std::sync::mpsc::Receiver<String>,
    std::thread::JoinHandle<()>,
) {
    let body = request_for(key);
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        // best effort: a test that stopped reading took the answer already
        let _ = tx.send(post(public, "/completion", &body));
    });
    (rx, handle)
}

/// R-M3-46 (I-1): the window counts a switch **attempt that starts, once each**. A host that
/// answers `Waiting` nine times — a lifecycle step is moving, the endpoint is not its quiet
/// fenced self — costs the attempt ten host calls and **one** place in the window: the phantom
/// starts the round-counting version left behind are gone, and the client whose request follows
/// the attempt is refused only by the cap that stands, not by the ten rounds of the one before.
#[test]
fn a_slow_switch_with_many_waiting_rounds_takes_one_place() {
    // The cap of two: the ten rounds of one attempt must leave room for the next one.
    let (host, _admission, _clock, public, private, gateway) = limited_fixture_with(Limits {
        switch_max_per_minute: 2,
        switch_retry: Duration::from_millis(10),
        switch_wait: Duration::from_secs(10),
        poll_interval: Duration::from_millis(5),
        ..Limits::DEFAULT
    });
    host.switch_publishes(four_row_view("beta", 2));
    host.switch_waits_for(9);
    let (arrived, backend) = answering(private, &served_answer("served-beta"));

    let first = post(public, "/completion", &request_for("beta"));

    assert!(
        first.starts_with("HTTP/1.1 200"),
        "the round after the host stopped answering `Waiting` is the switch: {first}"
    );
    arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();
    assert_eq!(
        host.switch_calls(),
        10,
        "nine `Waiting` rounds and the round that landed: the attempt asked the host ten times"
    );
    assert_eq!(
        gateway.switch_window_places(),
        1,
        "and the window holds ONE place for all ten rounds (R-M3-46)"
    );

    // The second attempt is admitted: the cap is two, and one is spent.
    host.switch_publishes(four_row_view("gamma", 3));
    let (arrived2, backend2) = answering(private, &served_answer("served-gamma"));

    let second = post(public, "/completion", &request_for("gamma"));

    assert!(
        second.starts_with("HTTP/1.1 200"),
        "a slow attempt costs no second place, so the cap is not full: {second}"
    );
    arrived2.recv_timeout(PATIENCE).unwrap();
    backend2.join().unwrap();
    assert_eq!(
        gateway.switch_window_places(),
        2,
        "two attempts, two places"
    );

    // The cap of two stands: the third is refused, and it asks the host for nothing.
    let calls = host.switch_calls();
    let third = post(public, "/completion", &request_for("delta"));
    assert!(
        third.starts_with("HTTP/1.1 503"),
        "the window is at its cap: {third}"
    );
    assert_eq!(body_of(&third)["error"]["code"], "switch_rate_limited");
    assert_eq!(
        host.switch_calls(),
        calls,
        "the refused request reached no host call"
    );
}

/// R-M3-46 (I-2): check and record are **one** operation, taken when the leader opens its
/// attempt. A leader that stands in its drain — the fence taken over a stream that runs, the host
/// call not reached — already holds the window's place, so the concurrent leader at the **other
/// endpoint** is refused by the cap and asks its host nothing. The version that checked the cap
/// at the attempt's opening and recorded only at the host call answered both leaders from the
/// same empty window and let the two of them start.
#[test]
fn concurrent_leaders_on_two_endpoints_never_exceed_the_cap() {
    // One place in the window, over both endpoints: the window is the gateway's own.
    let (host, _admission, _clock, public_a, private_a, gateway) = limited_fixture_with(Limits {
        switch_max_per_minute: 1,
        poll_interval: Duration::from_millis(5),
        switch_wait: Duration::from_secs(10),
        switch_retry: Duration::from_millis(10),
        ..Limits::DEFAULT
    });
    host.switch_publishes(four_row_view("beta", 2));
    // Leader A: a routed request that fences the endpoint and drains the stream that runs on it.
    // The backend answers the stream, and the switched request that follows it: the leader A of
    // this test is a real routed request, and it is served by the switch its attempt lands.
    let (release, seen, backend) = stream_then_switch(private_a, Some("served-beta"));
    let stream = stream_on_alpha(public_a);
    seen.recv_timeout(PATIENCE).unwrap();
    let (answer, leader_a) = ask(public_a, "beta");
    wait_until("the fence of the first leader", PATIENCE, || {
        gateway.switch_fences().len() == 1
    });

    // Leader B, at a second endpoint of the same gateway: its own gate and host, the gateway's
    // shared window (`switch_limit`) and registry (`switches`). The endpoint is a bound port of
    // its own that nothing here listens on: the switch's gate is keyed by the number, and a number
    // the kernel holds is one no other test is handed.
    let bound_b = Bound::bind();
    let public_b = bound_b.port();
    let (admission_b, _clock_b) = state_holding(public_b, "fixture", None);
    let host_b = Arc::new(FakeHost::new(admission_b.clone()));
    host_b.switch_publishes(four_row_view("gamma", 2));
    let context_b = context_at(&gateway, public_b, &host_b, admission_b);
    let target_b = crate::protocol::routing::SwitchTarget {
        public: public_b,
        model_key: "gamma".to_owned(),
        mode: None,
        overridden: false,
        lock_budget: Duration::ZERO,
    };

    let outcome = current_thread_runtime().block_on(switching::switch_to(
        &context_b,
        &target_b,
        Some("beta"),
    ));

    assert!(
        matches!(outcome, Err(GatewayError::SwitchRateLimited { max: 1, .. })),
        "the window's cap is the cap: a concurrent leader at another endpoint is refused: {outcome:?}"
    );
    assert_eq!(
        gateway.switch_window_places(),
        1,
        "the place A took at its attempt's opening is the window's one entry"
    );
    assert_eq!(
        host_b.switch_calls(),
        0,
        "the refused leader fenced nothing and asked its host nothing"
    );

    // A's attempt runs to its end: the stream finishes, the drain is quiet, the host switches.
    release.send(()).unwrap();
    let stream_answer = stream.join().unwrap();
    assert!(
        stream_answer.starts_with("HTTP/1.1 200"),
        "the stream the fence drained was answered whole: {stream_answer}"
    );
    let first = answer.recv_timeout(PATIENCE).unwrap();
    leader_a.join().unwrap();
    backend.join().unwrap();
    assert!(
        first.starts_with("HTTP/1.1 200"),
        "the leader that holds the place is served by its switch: {first}"
    );
    assert_eq!(
        gateway.switch_window_places(),
        1,
        "one attempt started, one place kept: the cap was never exceeded"
    );
    drop(context_b);
    drop(host_b);
    drop(bound_b);
}

/// R-M3-46: the place is **given back** when the host refuses the attempt before it stopped
/// anything — the memory preflight's 409, a state of the gate (the lease) — and **kept** when the
/// answer is a launch that failed after the stop. A cap of one is the shape: after a refusal that
/// stopped nothing the next switch starts, and after a failure of the launch it is refused.
#[test]
fn a_switch_the_host_refuses_gives_its_place_back() {
    let (host, _admission, _clock, public, private, gateway) = limited_fixture_with(Limits {
        switch_max_per_minute: 1,
        switch_backoff: Duration::ZERO,
        ..Limits::DEFAULT
    });

    // The preflight's 409: the host refused the ask, and the model that serves keeps serving.
    host.switch_refused_once(GatewayError::Conflict(Cause::message(
        "the memory preflight blocked this start: synthetic",
    )));
    let refused = post(public, "/completion", &request_for("beta"));
    assert!(
        refused.starts_with("HTTP/1.1 409"),
        "the preflight's 409 reaches its client: {refused}"
    );
    assert_eq!(
        gateway.switch_window_places(),
        0,
        "a switch the host refused before it stopped anything gave its place back"
    );

    // A state of the gate — the GPU lease — is the same: a state, not a start.
    host.switch_refused_once(GatewayError::Admission(
        crate::hibernation::AdmissionError::Blocked(
            crate::hibernation::BlockReason::GpuLeaseActive,
        ),
    ));
    let leased = post(public, "/completion", &request_for("beta"));
    assert!(
        leased.starts_with("HTTP/1.1 503"),
        "the lease answers the lease's words: {leased}"
    );
    assert_eq!(
        gateway.switch_window_places(),
        0,
        "and the lease took no place from the window"
    );

    // A switch that moved the endpoint kept its place, and the attempt whose host call never
    // happened at all — the dwell — gives it back too: `a_dwell_answer_takes_no_rate_limit_place`.
    host.switch_publishes(four_row_view("beta", 2));
    let (arrived, backend) = answering(private, &served_answer("served-beta"));
    let served = post(public, "/completion", &request_for("beta"));
    assert!(
        served.starts_with("HTTP/1.1 200"),
        "with the window empty, the switch starts and serves: {served}"
    );
    arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();
    assert_eq!(
        gateway.switch_window_places(),
        1,
        "the switch that moved the endpoint kept its place"
    );

    // A launch that failed **after** the stop is a switch that started: its place stands, and the
    // window of one is full for the next attempt at any target.
    host.switch_refused_once(GatewayError::SwitchFailed {
        model: "gamma".to_owned(),
        cause: "the synthetic start failed".to_owned(),
    });
    let failed = post(public, "/completion", &request_for("gamma"));
    assert!(
        failed.starts_with("HTTP/1.1 503"),
        "the launch that failed answers the generic words: {failed}"
    );
    assert_eq!(
        gateway.switch_window_places(),
        1,
        "the stopped-and-failed switch keeps its place: the window is at its cap"
    );
    let next = post(public, "/completion", &request_for("delta"));
    assert!(
        next.starts_with("HTTP/1.1 503"),
        "the attempt behind it is the cap's: {next}"
    );
    assert_eq!(body_of(&next)["error"]["code"], "switch_rate_limited");
}

/// R-M3-46, pinned at the gateway for the answer that never reaches the host at all: **the dwell**
/// (N-m5a). The fence's own `Dwell` answer ends the attempt before any host call, and the attempt
/// started no switch, so the window holds no place for it — and the cap of one is free for the
/// next attempt. No test stood here before: a regression that kept the place on the dwell passed
/// every test of the suite.
#[test]
fn a_dwell_answer_takes_no_rate_limit_place() {
    let (host, admission, clock, public, private, gateway) = limited_fixture_with(Limits {
        switch_max_per_minute: 1,
        ..Limits::DEFAULT
    });
    // The model the port runs became ready 5 s ago and the endpoint is not idle: inside the
    // 30 s dwell, a switch away from it is the dwell's own refusal.
    let target = admission
        .target()
        .expect("the fixture launch is remembered");
    *clock.lock_recover() = Duration::from_secs(5);
    admission.loading(target);
    admission.mark_ready();
    let mut permit = admission.admit(public).expect("the stream's ticket");
    permit
        .try_start()
        .expect("the endpoint is up")
        .expect("it runs");

    let refused = post(public, "/completion", &request_for("beta"));

    assert!(
        refused.starts_with("HTTP/1.1 503"),
        "the dwell answers: {refused}"
    );
    assert_eq!(
        body_of(&refused)["error"]["code"],
        "switch_dwell",
        "the dwell's own word: {refused}"
    );
    assert_eq!(host.switch_calls(), 0, "the dwell asks the host nothing");
    assert_eq!(
        gateway.switch_window_places(),
        0,
        "and takes no place from the window: the attempt fenced nothing and started nothing"
    );
    drop(permit);

    // The window is free: the cap of one is not spent by a refusal that started nothing. The
    // endpoint is idle now, so the dwell no longer holds it and the switch goes ahead.
    host.switch_publishes(four_row_view("beta", 2));
    let (arrived, backend) = answering(private, &served_answer("served-beta"));
    *clock.lock_recover() = Duration::from_secs(5);

    let served = post(public, "/completion", &request_for("beta"));

    assert!(
        served.starts_with("HTTP/1.1 200"),
        "the place the dwell gave back is the next attempt's: {served}"
    );
    arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();
    assert_eq!(
        gateway.switch_window_places(),
        1,
        "the place this time is the switch's, and it stands for the window"
    );
}

/// R-M3-46 with N-m1: the place belongs to the **attempt**, and a refusal before any stop gives it
/// back on **any** round, not only the first. The host answers `Waiting` for the first round (a
/// control operation is moving, the endpoint is not its quiet fenced self) and the memory
/// preflight's 409 on the second: the attempt fenced, drained, asked twice, stopped nothing and
/// started nothing — so the window stands empty again. The version that answered the `Waiting`
/// round by keeping the place left one place gone for the whole width of the window over a switch
/// that never began, and every later attempt at any target was the cap's.
#[test]
fn a_refusal_on_a_later_round_of_one_attempt_gives_its_place_back() {
    let (host, _admission, _clock, public, private, gateway) = limited_fixture_with(Limits {
        switch_max_per_minute: 1,
        switch_backoff: Duration::ZERO,
        switch_retry: Duration::from_millis(10),
        switch_wait: Duration::from_secs(10),
        poll_interval: Duration::from_millis(5),
        ..Limits::DEFAULT
    });
    host.switch_publishes(four_row_view("beta", 2));
    // Round 1: `Waiting`. Round 2: the preflight's 409, said before anything stops.
    host.switch_waits_for(1);
    host.switch_refused_once(GatewayError::Conflict(Cause::message(
        "the memory preflight blocked this start: synthetic",
    )));

    let refused = post(public, "/completion", &request_for("beta"));

    assert!(
        refused.starts_with("HTTP/1.1 409"),
        "the preflight's 409 reaches its client: {refused}"
    );
    assert_eq!(
        host.switch_calls(),
        2,
        "one `Waiting` round, then the round that is refused"
    );
    assert_eq!(
        gateway.switch_window_places(),
        0,
        "a refusal of a later round gives the attempt's place back (N-m1)"
    );

    // The window of one is free: the next attempt starts and is served by its switch.
    let (arrived, backend) = answering(private, &served_answer("served-beta"));

    let second = post(public, "/completion", &request_for("beta"));

    assert!(
        second.starts_with("HTTP/1.1 200"),
        "the place came back, so the cap is not spent: {second}"
    );
    arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();
    assert_eq!(
        gateway.switch_window_places(),
        1,
        "the switch that moved the endpoint keeps its place, for the whole width"
    );
}

/// N-m2 with R-M3-46: a credential the launch names and the keyring will not give is refused
/// **before** any stop — the host reads it outside the lifecycle lock, and the model that serves
/// keeps serving. That is the class of refusal whose place goes back, exactly as the preflight's
/// 409 and the gate's states; the client's answer is the same generic 503 words as any other host
/// refusal (BC-23), and the keyring's sentence goes to the event log. A locked keyring on a model
/// that names a credential must not cost the gateway a place per attempt per target.
#[test]
fn a_credential_read_refusal_gives_its_place_back() {
    let (host, _admission, _clock, public, private, gateway) = limited_fixture_with(Limits {
        switch_max_per_minute: 1,
        switch_backoff: Duration::ZERO,
        ..Limits::DEFAULT
    });
    host.switch_refused_once(GatewayError::CredentialRefused {
        model: "beta".to_owned(),
        cause: "the Secret Service keyring could not be asked for credential `hf-token`".to_owned(),
    });

    let refused = post(public, "/completion", &request_for("beta"));

    assert!(
        refused.starts_with("HTTP/1.1 503"),
        "the credential refusal answers the host refusal's words: {refused}"
    );
    assert_eq!(
        body_of(&refused)["error"]["code"],
        "model_unavailable",
        "and no new word on the wire: {refused}"
    );
    assert!(
        !refused.contains("keyring"),
        "the keyring's sentence never reaches the client: {refused}"
    );
    assert_eq!(
        gateway.switch_window_places(),
        0,
        "the refusal before any stop gave its place back (N-m2)"
    );

    // The cap of one is free again: the next attempt starts.
    host.switch_publishes(four_row_view("beta", 2));
    let (arrived, backend) = answering(private, &served_answer("served-beta"));

    let second = post(public, "/completion", &request_for("beta"));

    assert!(
        second.starts_with("HTTP/1.1 200"),
        "a keyring that refused once costs no place: {second}"
    );
    arrived.recv_timeout(PATIENCE).unwrap();
    backend.join().unwrap();
}

/// The fixture of the window's tests, over `limits`: the four-model catalog with `alpha` loaded,
/// the gateway's switch limit the limits' own (`switch_max_per_minute`).
fn limited_fixture_with(limits: Limits) -> HostFixture {
    let fixture = host_fixture_with(limits);
    let view = four_row_view("alpha", 1);
    fixture.5.publish_routing_view(Arc::new(RoutingView {
        epoch: Some(fixture.1.epoch()),
        ..view
    }));
    fixture
}

/// A runtime of the test's own thread, to drive one switch flow directly: the concurrent leader of
/// `concurrent_leaders_on_two_endpoints_never_exceed_the_cap` runs its attempt here, at its own
/// endpoint, while the gateway's runtime serves the other.
fn current_thread_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime to drive one switch flow")
}

/// The context of one endpoint of `gateway`: everything the listener of that port hands to its
/// connections, with the gateway's **shared** switch leaves — the window, the registry, the
/// backoffs, the notices — and this endpoint's own gate and host. The window is the gateway's,
/// shared by every endpoint (R-M3-38), which is what a leader at a second endpoint races on.
fn context_at(
    gateway: &Arc<GatewayPorts>,
    public: Port,
    host: &Arc<FakeHost>,
    admission: Hibernation,
) -> ConnectionContext {
    ConnectionContext {
        public,
        private: private_port(public).unwrap(),
        bound_host: Arc::from("127.0.0.1"),
        peer: std::net::IpAddr::from([127, 0, 0, 1]),
        auth: Arc::clone(&gateway.auth),
        switch_limit: Arc::clone(&gateway.switch_limit),
        host: {
            let downgraded: Weak<FakeHost> = Arc::downgrade(host);
            let as_trait: Weak<dyn GatewayHost> = downgraded;
            as_trait
        },
        admission,
        limits: gateway.limits,
        notices: Arc::clone(&gateway.notices),
        budget: Arc::clone(&gateway.budget),
        slots: Arc::clone(&gateway.slots),
        counters: Arc::clone(&gateway.counters),
        role_usage: Arc::clone(&gateway.role_usage),
        body_peer: None,
        routing: Arc::clone(&gateway.routing),
        routing_refresh: Arc::clone(&gateway.routing_refresh),
        switches: Arc::clone(&gateway.switches),
        switch_backoffs: Arc::clone(&gateway.switch_backoffs),
        switch_fences: Arc::clone(&gateway.switch_fences),
        switch_starts: Arc::clone(&gateway.switch_starts),
    }
}
