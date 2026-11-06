//! How many connections each remote address holds open.
//!
//! The cap on all connections keeps the gateway standing, but it is shared: a host that opens the
//! whole cap, and opens each connection again as its deadline closes it, leaves nothing for any
//! other client, the owner's own agents included. So an address may hold only so many
//! (`limits::MAX_CONNECTIONS_PER_PEER`); the clients on this machine, a swarm of agents behind one
//! loopback address, are bounded by the cap on all connections alone.
//!
//! Two questions, answered in that order (R-M3-47): **which cap** applies, read off the peer's own
//! canonical address (`::1` and an IPv4-mapped `::ffff:127.0.0.1` are this machine, and keeping
//! them under the peer cap was the regression this rule fixes); and **who shares** it, the /64 key
//! of BC-12, which moves a non-loopback IPv6 client into its prefix so that a host rotating its
//! temporary addresses buys itself no new places. [`Refusal`] names which cap a connection over
//! them ran into, and is what the 503 says.

use super::limits::Limits;
use crate::protocol::gateway::GatewayCode;
use crate::sync::LockExt;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex};

/// The open connections of each address. A leaf lock, held for one increment or decrement.
#[derive(Debug, Default)]
pub(super) struct PeerCounts {
    counts: Mutex<HashMap<IpAddr, usize>>,
}

/// One connection of an address. The count goes down when it is dropped, whichever way the
/// connection ends, an aborted task included.
#[derive(Debug)]
pub(super) struct PeerSlot {
    peers: Arc<PeerCounts>,
    address: IpAddr,
}

impl PeerCounts {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// A place for a connection from `peer`, or the number the address may hold, all of which it
    /// does.
    pub(super) fn admit(
        self: &Arc<Self>,
        peer: IpAddr,
        limits: &Limits,
    ) -> Result<PeerSlot, usize> {
        // R-M3-47: the **peer's own address** decides which cap applies, before any keying: the
        // clients of this machine — `127.0.0.1`, `::1`, and an IPv4-mapped loopback, which is not
        // `is_loopback` until it is canonicalized — keep the loopback cap. Then the counts key on
        // [`peer_key`]: an IPv4 client of a dual-stack socket as its own address, and a moving
        // non-loopback IPv6 client as one /64 (BC-12).
        let canonical = peer.to_canonical();
        let limit = if canonical.is_loopback() {
            limits.loopback_connections
        } else {
            limits.peer_connections
        };
        let address = peer_key(canonical);
        let mut counts = self.counts.lock_recover();
        let held = counts.entry(address).or_insert(0);
        if *held >= limit {
            // An address that holds nothing is not remembered.
            if *held == 0 {
                counts.remove(&address);
            }
            return Err(limit);
        }
        *held += 1;
        drop(counts);
        Ok(PeerSlot {
            peers: Arc::clone(self),
            address,
        })
    }

    /// How many addresses hold a connection.
    #[cfg(test)]
    pub(super) fn addresses(&self) -> usize {
        self.counts.lock_recover().len()
    }
}

impl Drop for PeerSlot {
    fn drop(&mut self) {
        let mut counts = self.peers.counts.lock_recover();
        if let Some(held) = counts.get_mut(&self.address) {
            *held = held.saturating_sub(1);
            if *held == 0 {
                counts.remove(&self.address);
            }
        }
    }
}

/// The key a remote address counts under: an IPv4 address — a mapped one canonicalized to it
/// first (M-11) — as itself, and an IPv6 address as the **/64** it lives in (BC-12). A client
/// that rotates its temporary addresses is one client: the caps of this port — the open
/// connections here, the body share in `budget` — key on the same /64, so the same prefix
/// cannot buy itself a new allowance by changing its address. The key says **who shares a cap**;
/// which cap that is is decided from the peer's own address, before this keying (R-M3-47).
pub(super) fn peer_key(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => {
            // The /64: the four leading 16-bit groups, the low 64 bits zeroed.
            let [a, b, c, d, ..] = v6.segments();
            IpAddr::V6(Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
        }
    }
}

/// Which cap a refused connection ran into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// The gateway holds as many connections as it may.
    Total,
    /// The client's address holds as many as it may, `limit`.
    Peer { limit: usize },
}

impl Refusal {
    /// What the 503 tells the client.
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::Total => "too many open connections to the inference endpoint; try again shortly",
            Self::Peer { .. } => {
                "too many open connections from this address to the inference endpoint; try again shortly"
            }
        }
    }

    /// The `code` of that answer, which says which of the two caps was reached (BC-01).
    pub(super) fn code(self) -> GatewayCode {
        match self {
            Self::Total => GatewayCode::ConnectionsFull,
            Self::Peer { .. } => GatewayCode::PeerConnectionsFull,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(last: u8) -> IpAddr {
        IpAddr::from([10, 0, 0, last])
    }

    fn limits(per_peer: usize, loopback: usize) -> Limits {
        Limits {
            peer_connections: per_peer,
            loopback_connections: loopback,
            ..Limits::DEFAULT
        }
    }

    #[test]
    fn an_address_holds_as_many_connections_as_it_may_and_no_more() {
        let peers = PeerCounts::new();
        let limits = limits(2, 100);

        let first = peers.admit(peer(1), &limits).unwrap();
        let second = peers.admit(peer(1), &limits).unwrap();

        assert!(peers.admit(peer(1), &limits).is_err());
        // Another address is not held to the first one's count.
        assert!(peers.admit(peer(2), &limits).is_ok());
        drop(first);
        assert!(peers.admit(peer(1), &limits).is_ok());
        drop(second);
    }

    #[test]
    fn a_place_is_given_back_by_dropping_it_and_an_empty_address_is_forgotten() {
        let peers = PeerCounts::new();
        let limits = limits(1, 100);

        let slot = peers.admit(peer(1), &limits).unwrap();
        assert_eq!(peers.addresses(), 1);
        drop(slot);

        assert_eq!(peers.addresses(), 0);
        assert!(peers.admit(peer(1), &limits).is_ok());
    }

    #[test]
    fn the_clients_of_this_machine_have_a_limit_of_their_own() {
        let peers = PeerCounts::new();
        let limits = limits(1, 3);
        let local = IpAddr::from([127, 0, 0, 1]);

        let held: Vec<_> = (0..3)
            .map(|_| peers.admit(local, &limits).unwrap())
            .collect();

        assert!(peers.admit(local, &limits).is_err());
        // 127.0.0.2 and the IPv6 loopback are this machine too, each with its own count.
        assert!(peers.admit(IpAddr::from([127, 0, 0, 2]), &limits).is_ok());
        assert!(
            peers
                .admit(IpAddr::from(std::net::Ipv6Addr::LOCALHOST), &limits)
                .is_ok()
        );
        drop(held);
    }

    #[test]
    fn an_ipv4_client_of_a_dual_stack_socket_is_one_address_with_its_ipv4_self() {
        let peers = PeerCounts::new();
        let limits = limits(1, 100);
        let mapped = IpAddr::from(std::net::Ipv4Addr::new(10, 0, 0, 1).to_ipv6_mapped());

        let first = peers.admit(peer(1), &limits).unwrap();

        assert!(peers.admit(mapped, &limits).is_err());
        drop(first);
    }

    /// R-M3-47: the peer's **own** address decides the cap, and only a non-loopback IPv6 peer is
    /// moved into its /64. A client of `::1` — the address a dual-stack `localhost` bind answers
    /// first — is a client of this machine and keeps the loopback cap, and so is an IPv4-mapped
    /// loopback (`::ffff:127.0.0.1`), which is not `is_loopback` before it is canonicalized.
    #[test]
    fn an_ipv6_loopback_client_keeps_the_loopback_cap() {
        let peers = PeerCounts::new();
        // The peer cap of one: were the IPv6 loopback counted under it, the second connection
        // would be refused. The loopback cap is three.
        let limits = limits(1, 3);
        let v6_loopback = IpAddr::from(std::net::Ipv6Addr::LOCALHOST);
        let mapped_loopback = IpAddr::from(std::net::Ipv4Addr::LOCALHOST.to_ipv6_mapped());

        let held: Vec<_> = (0..3)
            .map(|_| peers.admit(v6_loopback, &limits).unwrap())
            .collect();

        assert!(
            peers.admit(v6_loopback, &limits).is_err(),
            "the loopback cap still bounds the loopback, at its own number"
        );
        drop(held);
        // The mapped loopback is this machine too, and one /64 of a real IPv6 client is not.
        assert!(
            peers.admit(v6_loopback, &limits).is_ok(),
            "a place given back is a place for the next connection"
        );
        assert!(
            peers.admit(mapped_loopback, &limits).is_ok(),
            "::ffff:127.0.0.1 is a client of this machine, not a peer of 32"
        );
        let far = IpAddr::from([
            0x2001, 0x0db8, 0x1234, 0x5678, 0x0000, 0x0000, 0x0000, 0x0001,
        ]);
        let far_one = peers.admit(far, &limits).unwrap();
        assert!(
            peers.admit(far, &limits).is_err(),
            "a non-loopback IPv6 client is one peer cap, keyed by its /64"
        );
        let far_two = IpAddr::from([
            0x2001, 0x0db8, 0x1234, 0x5678, 0xdead, 0xbeef, 0xcafe, 0xf00d,
        ]);
        assert!(
            peers.admit(far_two, &limits).is_err(),
            "the second address of the same /64 shares the one place"
        );
        drop(far_one);
    }

    /// M-11: the key canonicalizes on its own, so a caller that hands it the peer as the socket
    /// saw it — an IPv4 client of a dual-stack socket, mapped — lands on the same key as the
    /// plain IPv4 address. The loopback decision is **not** here: `admit` reads it off the
    /// peer's own address before the /64 (R-M3-47).
    #[test]
    fn the_key_canonicalizes_first_and_an_ipv6_address_is_its_sixty_four() {
        let mapped = IpAddr::from(std::net::Ipv4Addr::new(10, 0, 0, 1).to_ipv6_mapped());
        assert_eq!(peer_key(mapped), peer_key(peer(1)));
        let one = IpAddr::from([
            0x2001, 0x0db8, 0x1234, 0x5678, 0x0000, 0x0000, 0x0000, 0x0001,
        ]);
        let two = IpAddr::from([
            0x2001, 0x0db8, 0x1234, 0x5678, 0xdead, 0xbeef, 0xcafe, 0xf00d,
        ]);
        assert_eq!(peer_key(one), peer_key(two), "one /64 is one key");
        assert_eq!(
            peer_key(IpAddr::from(std::net::Ipv6Addr::LOCALHOST)),
            IpAddr::from(std::net::Ipv6Addr::UNSPECIFIED),
            "the loopback's key is the zeroed prefix, and the cap was decided before it"
        );
    }

    /// BC-12: a moving IPv6 client is one address. The counts key on the **/64**, so the
    /// temporary addresses of one subnet — the clients of a whole LAN segment — share one cap,
    /// and a host that changes its address gains no new places.
    #[test]
    fn one_sixty_four_of_an_ipv6_client_is_one_address() {
        let peers = PeerCounts::new();
        let limits = limits(2, 100);
        let one = IpAddr::from([
            0x2001, 0x0db8, 0x1234, 0x5678, 0x0000, 0x0000, 0x0000, 0x0001,
        ]);
        let two = IpAddr::from([
            0x2001, 0x0db8, 0x1234, 0x5678, 0xdead, 0xbeef, 0xcafe, 0xf00d,
        ]);
        let other = IpAddr::from([
            0x2001, 0x0db8, 0x1234, 0x5679, 0x0000, 0x0000, 0x0000, 0x0001,
        ]);

        let first = peers.admit(one, &limits).unwrap();
        let second = peers.admit(two, &limits).unwrap();

        assert!(
            peers.admit(two, &limits).is_err(),
            "the two addresses are one /64, and the cap is per /64"
        );
        assert!(
            peers.admit(other, &limits).is_ok(),
            "the next /64 is its own address"
        );
        drop((first, second));
        assert_eq!(peers.addresses(), 0);
    }
}
