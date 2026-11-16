//! Self-tests of `linger_on`: the fixture leaves the port the way the kernel's table says, which is
//! what every test that stands on it relies on.

use super::linger::{Reuse, linger_on};
use crate::inference_gateway::bind_exclusively;
use crate::testkit::reserve_port;
use crate::units::Port;
use std::io::ErrorKind;
use std::net::TcpListener;

fn std_bind(port: Port) -> std::io::Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", port.get()))
}

fn refused(port: Port) -> bool {
    std::net::TcpStream::connect(("127.0.0.1", port.get()))
        .is_err_and(|error| error.kind() == ErrorKind::ConnectionRefused)
}

#[test]
fn an_unflagged_listener_leaves_a_port_no_bind_can_take() {
    let port = Port::from(reserve_port());
    linger_on(port, Reuse::Unflagged).unwrap();

    assert_eq!(std_bind(port).unwrap_err().kind(), ErrorKind::AddrInUse);
    assert_eq!(
        bind_exclusively(port).unwrap_err().kind(),
        ErrorKind::AddrInUse
    );
    assert!(refused(port), "nothing listens on a lingering port");
}

#[test]
fn a_reuseaddr_listener_leaves_a_port_only_the_strict_bind_cannot_take() {
    let port = Port::from(reserve_port());
    linger_on(port, Reuse::Address).unwrap();

    assert!(
        bind_exclusively(port).is_err(),
        "the strict bind meets the lingering connection"
    );
    assert!(refused(port));
    assert!(
        std_bind(port).is_ok(),
        "the standard library's bind carries the same flag as the listener"
    );
}

#[test]
fn a_reuseport_listener_leaves_a_port_the_standard_library_cannot_take() {
    let port = Port::from(reserve_port());
    linger_on(port, Reuse::Port).unwrap();

    assert_eq!(std_bind(port).unwrap_err().kind(), ErrorKind::AddrInUse);
    assert!(bind_exclusively(port).is_err());
    assert!(refused(port));
}

#[test]
fn the_strict_bind_needs_no_runtime_and_leaves_no_listener_behind() {
    let port = Port::from(reserve_port());

    bind_exclusively(port).unwrap();

    // The strict bind closed its socket: the port binds again, and nothing lingers.
    bind_exclusively(port).unwrap();
    assert!(std_bind(port).is_ok());
}
