//! The names other devices of the home network reach this machine by, for a port bound beyond
//! the loopback ("Im Heimnetz erreichbar"): an address of one of its own network interfaces, its
//! host name, and that name's `.local` (mDNS) form.
//!
//! The `Host` rule of `auth` compares a request's `Host` with the bound host. A port bound to
//! `0.0.0.0` (or `::`) answers on every interface, and a device of the network addresses it as
//! `192.168.1.20:8081` or `my-pc:8081`, never as `0.0.0.0`: without these names every such
//! request was 403 `host_forbidden`, the key notwithstanding. The DNS-rebinding rule stays
//! whole where it matters: a loopback bind never asks this module, and a rebinding page sends its
//! **own** domain as the `Host`, which is no address and no host name of this machine.
//!
//! Whether an address is this machine's is asked of the system itself, without a list of
//! interfaces: a UDP socket binds to a local address only (`EADDRNOTAVAIL` /
//! `WSAEADDRNOTAVAIL` for any other), and nothing is sent.

use std::net::{IpAddr, SocketAddr, UdpSocket};

/// Whether `name` (a `Host` or `Origin` host, port and brackets cut) names this machine on its
/// network: one of its interface addresses, its host name, or `<host name>.local`, case-free.
/// The unspecified and the multicast addresses name no machine.
pub(super) fn names_this_machine(name: &str) -> bool {
    match name.parse::<IpAddr>() {
        Ok(ip) => is_own_address(ip),
        Err(_) => {
            crate::platform::machine::host_name().is_some_and(|host| is_host_name(name, &host))
        }
    }
}

/// Whether `ip` is an address of one of this machine's interfaces.
fn is_own_address(ip: IpAddr) -> bool {
    !ip.is_unspecified() && !ip.is_multicast() && UdpSocket::bind(SocketAddr::new(ip, 0)).is_ok()
}

/// Whether `name` is `host` or its mDNS form `host.local`, case-free.
fn is_host_name(name: &str, host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    let name = name.strip_suffix('.').unwrap_or(name);
    if name.eq_ignore_ascii_case(host) {
        return true;
    }
    name.get(..host.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(host))
        && name
            .get(host.len()..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(".local"))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn the_host_name_and_its_local_form_name_this_machine_case_free_and_nothing_else_does() {
        assert!(is_host_name("my-pc", "MY-PC"));
        assert!(is_host_name("My-Pc.local", "my-pc"));
        assert!(is_host_name("my-pc.", "my-pc"));
        assert!(!is_host_name("my-pc.evil.example", "my-pc"));
        assert!(!is_host_name("my-pc2", "my-pc"));
        assert!(!is_host_name("", ""));
        if let Some(host) = crate::platform::machine::host_name() {
            assert!(names_this_machine(&host.to_ascii_uppercase()));
            assert!(names_this_machine(&format!("{host}.local")));
        }
        assert!(!names_this_machine("evil.example"));
    }

    #[test]
    fn an_address_names_this_machine_only_when_one_of_its_interfaces_holds_it() {
        assert!(names_this_machine("127.0.0.1"));
        // TEST-NET-1 (RFC 5737): reserved for documentation, the address of no interface.
        assert!(!names_this_machine("192.0.2.1"));
        assert!(!names_this_machine("0.0.0.0"));
        assert!(!names_this_machine("::"));
        assert!(!names_this_machine("224.0.0.1"));
        if let Some(lan) = outbound_address() {
            assert!(names_this_machine(&lan.to_string()), "{lan}");
        }
    }

    /// The address this machine would send from towards a documentation address: an address of
    /// one of its interfaces when it has a route, found without sending anything.
    pub(in super::super) fn outbound_address() -> Option<IpAddr> {
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect("192.0.2.1:9").ok()?;
        let ip = socket.local_addr().ok()?.ip();
        (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
    }
}
