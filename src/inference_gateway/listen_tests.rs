//! The replacing of a public listener (`listen.rs`): a listener handed over standing must stand
//! where the publish rule read, and a listener that fails to stand must leave the previous one
//! serving. The rule itself is `auth_tests`; the accept loop is `accept_tests`.

use super::core_tests::{FIXTURE_TOKEN, FakeHost, state_holding};
use super::limits::Limits;
use super::*;
use crate::telemetry::EventLog;
use crate::testkit::Bound;
use std::net::TcpStream;

/// A gateway that publishes what `auth` allows, and the host it holds weakly: the host lives as
/// long as the caller keeps it.
fn gateway_with(public: Port, auth: Arc<Auth>) -> (Arc<FakeHost>, Arc<GatewayPorts>) {
    let (admission, _clock) = state_holding(public, "fixture", None);
    let host = Arc::new(FakeHost::new(admission.clone()));
    let events = Arc::new(Mutex::new(EventLog::new(100)));
    let gateway = GatewayPorts::with_auth(&host, events, admission, Limits::DEFAULT, auth).unwrap();
    (host, gateway)
}

/// The gateway of a token, which publishes a bind on the world too (D-003).
fn token_gateway(public: Port) -> (Arc<FakeHost>, Arc<GatewayPorts>) {
    let token = GatewayToken::new(FIXTURE_TOKEN.into());
    gateway_with(public, Auth::token(token, Vec::new()))
}

/// The host the gateway's listener of `public` serves, when it has one.
fn host_of(gateway: &GatewayPorts, public: Port) -> Option<String> {
    let listeners = gateway.listeners.lock_recover();
    listeners.get(&public).map(|listener| listener.host.clone())
}

/// A public port of the pool's claimed pair, for the tests that **rebind** it: the number must
/// stay this test's own across the moment between the old listener closing and the new one
/// binding, which a number from the kernel's ephemeral range does not promise.
fn claimed_public() -> Port {
    Port::from(crate::test_ports::reserve_gateway_port_claimed(true))
}

/// The publish rule read `127.0.0.1`; a listener that stands on the world would be served as a
/// loopback one if the host string alone decided.
#[test]
fn a_listener_on_the_world_is_not_served_as_a_loopback_one() {
    let standing = Bound::on("0.0.0.0");
    let public = standing.port();
    let (_host, gateway) = gateway_with(public, Auth::open());

    let refused = gateway.serve_on(standing.into_listener(), "127.0.0.1", public);

    assert!(
        matches!(&refused, Err(ListenError::Bind { host, .. }) if host == "127.0.0.1"),
        "a listener that stands elsewhere is a bind that failed: {refused:?}"
    );
    assert_eq!(host_of(&gateway, public), None, "nothing serves the port");
}

/// A listener that stands on a port other than the one asked for is not that port's listener.
#[test]
fn a_listener_on_another_port_is_not_served_as_the_port_asked_for() {
    let asked = Bound::bind();
    let public = asked.port();
    let (_host, gateway) = gateway_with(public, Auth::open());
    let stray = Bound::bind().into_listener();

    let refused = gateway.serve_on(stray, "127.0.0.1", public);

    assert!(
        matches!(&refused, Err(ListenError::Bind { public: at, .. }) if *at == public),
        "{refused:?}"
    );
    assert_eq!(host_of(&gateway, public), None, "nothing serves the port");
}

/// A listener that fails to stand, after the previous one was retired, puts the previous one back
/// on the host it served, whichever path asked for the replacement.
#[test]
fn a_replacement_that_fails_to_stand_leaves_the_previous_listener_serving() {
    let public = claimed_public();
    let (_host, gateway) = token_gateway(public);
    gateway.ensure(public).unwrap();
    assert_eq!(host_of(&gateway, public).as_deref(), Some("127.0.0.1"));

    let failed = gateway.replace_listener(public, "0.0.0.0", |_taken| {
        Err(ListenError::NonBlocking(io::Error::other("injected")))
    });

    assert!(
        matches!(failed, Err(ListenError::NonBlocking(_))),
        "{failed:?}"
    );
    assert_eq!(
        host_of(&gateway, public).as_deref(),
        Some("127.0.0.1"),
        "the loopback listener is back"
    );
    TcpStream::connect(("127.0.0.1", public.get())).expect("the restored listener accepts");
}

/// The hand-over of a listener the gateway refuses is such a replacement: the public port is not
/// left without a listener.
#[test]
fn a_refused_hand_over_leaves_the_previous_listener_serving() {
    let public = claimed_public();
    let (_host, gateway) = token_gateway(public);
    gateway.ensure(public).unwrap();
    // The world bind of a token is published, so the rule lets the retire happen; the listener
    // stands on a port of its own, so the hand-over is refused after it.
    let stray = Bound::on("0.0.0.0").into_listener();

    let refused = gateway.serve_on(stray, "0.0.0.0", public);

    assert!(
        matches!(refused, Err(ListenError::Bind { .. })),
        "{refused:?}"
    );
    assert_eq!(
        host_of(&gateway, public).as_deref(),
        Some("127.0.0.1"),
        "the loopback listener is back"
    );
    TcpStream::connect(("127.0.0.1", public.get())).expect("the restored listener accepts");
}
