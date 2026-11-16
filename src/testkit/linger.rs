//! A loopback port the way a stopped engine leaves it: nothing listens on it, and the remains of a
//! connection hold it for the kernel's minute. Test builds, Unix only.
//!
//! [`linger_on`] makes a listener with the reuse flag of the engine it stands for, lets one client
//! connect, closes the **server** side first (an engine answering `Connection: close` does so), lets
//! the client see the end and close, and drops the listener. What stays is a connection of the
//! server side in `TIME_WAIT` (or `FIN_WAIT2`), which holds the port against a later bind that
//! carries another flag than the listener's: the same table of kernel facts the supervisor's
//! `backend_port` is written against. Nothing listens afterwards, so a connect is refused.

use crate::units::Port;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use tokio::io::AsyncReadExt;
use tokio::net::{TcpSocket, TcpStream};

/// The reuse flag the listener that leaves the connection carries.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Reuse {
    /// No flag: nothing may bind the port while the connection lingers, not even a bind with the
    /// same.
    Unflagged,
    /// `SO_REUSEADDR` alone: the standard library's bind, llama.cpp and the Python servers.
    Address,
    /// `SO_REUSEPORT` alone: upstream NInfer (`cpp-httplib`'s default).
    Port,
}

/// Leaves a lingering connection on `port`, made by a listener with `reuse`.
pub(crate) fn linger_on(port: Port, reuse: Reuse) -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()?;
    runtime.block_on(async {
        let socket = TcpSocket::new_v4()?;
        socket.set_reuseaddr(matches!(reuse, Reuse::Address))?;
        socket.set_reuseport(matches!(reuse, Reuse::Port))?;
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port.get()));
        socket.bind(address)?;
        let listener = socket.listen(1)?;
        let mut client = TcpStream::connect(address).await?;
        let (server, _) = listener.accept().await?;
        drop(server);
        // The end of the server side is the client's EOF; closing after it leaves the server's
        // socket as the one that closed first.
        let mut rest = Vec::new();
        client.read_to_end(&mut rest).await?;
        drop(client);
        drop(listener);
        Ok(())
    })
}
