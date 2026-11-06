//! Loopback ports a test **binds** at the moment it names them: the kernel chooses the number and
//! a listener holds it from the bind on, so no number is ever handed out before it is bound.
//!
//! `crate::test_ports` hands a test a number that code under test binds later, which is a window
//! every other process on the host can walk into; these helpers have no such window. Where a port
//! must be known before anything binds — a backend port derived from a public one, a port written
//! into a child's command line — the pool stays, and the test that uses it says so.
//!
//! A public port bound here is handed to the gateway with `GatewayPorts::serve_on` (test builds
//! only; the daemon binds through `ensure_host`), so the accept loop stands on a number that was
//! bound first. Start at [`Bound`].

use crate::test_ports::{SLICES, claim_directories, open_claim_file};
use crate::units::Port;
use std::fs::File;
use std::net::TcpListener;

/// The host [`Bound::bind`] binds on: the loopback, which is what an open gateway port is
/// published on (D-003).
const LOOPBACK: &str = "127.0.0.1";

/// A listener on one host and the port the kernel gave it. The listener lives as long as the
/// value does, so the number is in the kernel's socket table from the bind to the hand-over.
pub(crate) struct Bound {
    host: String,
    port: Port,
    listener: TcpListener,
}

impl Bound {
    /// Binds `127.0.0.1:0`: the kernel's own choice, held by the listener this returns.
    pub(crate) fn bind() -> Self {
        Self::on(LOOPBACK)
    }

    /// Binds `host:0`, for the tests whose public port stands on the world (a bind only a token
    /// publishes, never an open one).
    pub(crate) fn on(host: &str) -> Self {
        let listener = TcpListener::bind((host, 0)).expect("bind a port the kernel chooses");
        let port = Port::from(listener.local_addr().expect("the bound address").port());
        Self {
            host: host.to_owned(),
            port,
            listener,
        }
    }

    /// The number the kernel gave, which is bound.
    pub(crate) fn port(&self) -> Port {
        self.port
    }

    /// The host `port` is bound on, which is the host the listener serves.
    pub(crate) fn host(&self) -> &str {
        &self.host
    }

    /// Hands the binding over, to the code that listens on it: a gateway's `serve_on`, a fake
    /// backend's accept loop.
    pub(crate) fn into_listener(self) -> TcpListener {
        self.listener
    }
}

/// The claim on the first slice of the test-port pool at or after `first` that this process can
/// take **outside** the pool: a second open file description of one lock file is a second holder
/// to `flock`, the same answer a second test binary of the same worktree gives, and the stand-in
/// the slice self-tests build on. The lock lives in the returned [`File`], which the caller keeps
/// for as long as the slice must stay foreign.
///
/// `None` when this host has no claim directory to lock in; a panic when every slice is held,
/// which is the pool's own exhaustion and not something a test can work around.
pub(crate) fn claim_pool_slice(first: usize) -> Option<(usize, File)> {
    let directory = claim_directories().first().cloned()?;
    for slice in (first..SLICES).chain(0..first) {
        let file = open_claim_file(&directory, slice).expect("a lock file of the claim directory");
        match file.try_lock() {
            Ok(()) => return Some((slice, file)),
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(error)) => panic!("lock slice {slice}: {error}"),
        }
    }
    panic!("every slice of the pool is held by another process");
}
