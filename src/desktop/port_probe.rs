//! Whether a port the person enters is already taken (WIN-220): one bind probe on the loopback, in
//! the family of the address the public port is bound on, made when the port is entered and not
//! when a model next starts.
//!
//! The probe binds and lets go at once: it holds nothing and starts nothing. A bind refused as
//! "address in use" is a port another program holds; any other answer (a port the system reserves,
//! a family the machine has no loopback for) is not called taken here, because the words the
//! window says for a taken port would not be true of it, and the start says what it is.
//! The loopback is what is probed, never the wildcard: a wildcard bind is what makes a firewall
//! ask, and the public port listens on the loopback unless the catalog says otherwise.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};

/// The address family of the loopback a probe binds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoopbackFamily {
    /// `127.0.0.1`.
    V4,
    /// `::1`.
    V6,
}

impl LoopbackFamily {
    /// The family of the address the public port is bound on: IPv6 for an address with a colon
    /// (`::1`, `::`), else IPv4.
    pub fn of_address(address: &str) -> Self {
        if address.contains(':') {
            Self::V6
        } else {
            Self::V4
        }
    }

    fn loopback(self, port: u16) -> SocketAddr {
        match self {
            Self::V4 => SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            Self::V6 => SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
        }
    }
}

/// Whether another program holds `port` on the loopback of `family`. Port `0` is never taken: it
/// is not a port a person can choose.
pub fn port_taken(port: u16, family: LoopbackFamily) -> bool {
    if port == 0 {
        return false;
    }
    match TcpListener::bind(family.loopback(port)) {
        Ok(_probe) => false,
        Err(error) => error.kind() == ErrorKind::AddrInUse,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WIN-220: a port another listener holds is taken, as often as it is asked; port `0` never is.
    #[test]
    fn a_port_a_listener_holds_is_taken() {
        let held = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port");
        let port = held.local_addr().expect("its address").port();
        assert!(port_taken(port, LoopbackFamily::V4));
        assert!(port_taken(port, LoopbackFamily::V4), "asked twice");
        assert!(!port_taken(0, LoopbackFamily::V4));
    }

    #[test]
    fn the_family_follows_the_bound_address() {
        assert_eq!(LoopbackFamily::of_address("127.0.0.1"), LoopbackFamily::V4);
        assert_eq!(LoopbackFamily::of_address("0.0.0.0"), LoopbackFamily::V4);
        assert_eq!(LoopbackFamily::of_address("::1"), LoopbackFamily::V6);
        assert_eq!(LoopbackFamily::of_address(""), LoopbackFamily::V4);
    }
}
