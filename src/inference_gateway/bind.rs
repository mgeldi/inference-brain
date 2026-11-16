//! Binding the public port: resolving the host the plan named, and the bind that retries
//! `EADDRINUSE` for a few milliseconds; and the strict bind the supervisor judges an engine's
//! private port by. The listener's life (tracking, retiring, restoring) is in `inference_gateway`;
//! this holds the steps that touch the network stack.

use super::ListenError;
use crate::units::Port;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::time::Duration;

/// Binding the public port again right after its listener closed can still meet `EADDRINUSE`.
const REBIND_ATTEMPTS: u32 = 5;
const REBIND_DELAY: Duration = Duration::from_millis(50);

pub(super) fn resolve_public_host(
    host: &str,
    public: Port,
) -> Result<Vec<SocketAddr>, ListenError> {
    use std::net::ToSocketAddrs;
    let addresses = (host, public.get())
        .to_socket_addrs()
        .map_err(ListenError::ResolveHost)?
        .collect::<Vec<_>>();
    if addresses.is_empty() {
        return Err(ListenError::NoAddress);
    }
    Ok(addresses)
}

/// Binds the first of `addresses` that accepts it. A port that a forked child still holds
/// open, or that the previous listener has not released yet, answers `EADDRINUSE` for a few
/// milliseconds; only that error is retried, every other one is final.
pub(super) fn bind_with_retry(
    addresses: &[SocketAddr],
    attempts: u32,
    delay: Duration,
) -> io::Result<TcpListener> {
    let mut attempt = 1;
    loop {
        match TcpListener::bind(addresses) {
            Err(error) if error.kind() == io::ErrorKind::AddrInUse && attempt < attempts => {
                attempt += 1;
                std::thread::sleep(delay);
            }
            other => return other,
        }
    }
}

/// Binds the public listener on `addresses`, retrying the few milliseconds a port stays in use.
pub(super) fn bind_public_addresses(addresses: &[SocketAddr]) -> io::Result<TcpListener> {
    bind_with_retry(addresses, REBIND_ATTEMPTS, REBIND_DELAY)
}

/// Binds `127.0.0.1:port` with **no reuse flag**, the strictest bind an engine can make, and drops
/// the socket at once: it never listens, so it leaves no connection behind. `Ok` says the port is
/// free of everything, a lingering connection included.
///
/// The standard library's `TcpListener::bind` sets `SO_REUSEADDR` on Unix, and Linux lets a bind
/// pass a lingering connection only when the binder and the listener that left it carry the same
/// flag; a bind with none passes only when nothing lingers, and then every engine can bind.
/// `tokio::net::TcpSocket` sets no flag and needs no runtime to bind; it is safe code and builds on
/// Windows too.
pub(crate) fn bind_exclusively(port: Port) -> io::Result<()> {
    let socket = tokio::net::TcpSocket::new_v4()?;
    socket.bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port.get())))
}
