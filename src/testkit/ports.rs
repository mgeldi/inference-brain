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

use crate::test_ports::{
    POOL, POOL_START, SLICE_SIZE, SLICES, claim_directories, in_pool, is_free, open_claim_file,
    public_port, slice_of,
};
use crate::units::Port;
use std::fs::File;
use std::net::TcpListener;

/// The host [`Bound::bind`] binds on: the loopback, which is what an open gateway port is
/// published on.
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

/// A block of consecutive backend ports with the public ports they are derived from, claimed
/// for one test: a slice of the pool no draw of this or any other run hands out, so the code under
/// test may **choose** a port in it (the supervisor's backend port, taken from the window after the
/// derived one when that lingers: `supervisor::backend_port`) without meeting a port another test
/// has drawn and not bound yet.
pub(crate) struct GatewayBlock {
    /// The first backend port of the block: the one derived from [`Self::public`].
    pub(crate) first: Port,
    /// The public port the first backend port is derived from. Outside the pool, and so are the
    /// public ports of the rest of the block, which `public + n` names for the port `first + n`.
    pub(crate) public: Port,
    width: u16,
    _held: File,
}

impl GatewayBlock {
    /// Whether `port` is one of the backend ports of the block.
    pub(crate) fn contains(&self, port: Port) -> bool {
        self.range().contains(&port.get())
    }

    /// The backend ports of the block, for a closure that outlives the borrow.
    pub(crate) fn range(&self) -> std::ops::Range<u16> {
        self.first.get()..self.first.get() + self.width
    }
}

/// Claims a slice of the pool and a block of `width` ports in it whose backend ports and whose
/// public ports (`backend_port` inverted) are all free to bind and lie outside the pool, so that a
/// gateway on the public port of the first and a listener on any other public port of the block
/// each stand on a number only this test uses. `None` when this host has no claim directory.
///
/// A panic when `width` is more than a slice, and when no slice of the pool has such a block,
/// which is the pool's own exhaustion.
pub(crate) fn claim_gateway_block(width: u16) -> Option<GatewayBlock> {
    assert!(width <= SLICE_SIZE, "a block is within one slice");
    let mut rejected = Vec::new();
    let mut from = 0;
    loop {
        let (slice, held) = claim_pool_slice(from)?;
        let start = POOL_START + u16::try_from(slice).expect("a slice index fits") * SLICE_SIZE;
        let found = (start..=start + SLICE_SIZE - width).find(|first| {
            (*first..*first + width).all(|private| {
                let public = public_port(private);
                !in_pool(public) && is_free(private) && is_free(public)
            })
        });
        if let Some(first) = found {
            return Some(GatewayBlock {
                first: Port::from(first),
                public: Port::from(public_port(first)),
                width,
                _held: held,
            });
        }
        // The slice's public ports are in the pool or taken: keep it held while the next is asked
        // for, so the same slice is not offered again.
        rejected.push(held);
        assert!(
            rejected.len() < SLICES,
            "no slice of the pool has a block of {width} ports with free public ports"
        );
        from = slice + 1;
    }
}

/// Claims `port` for the caller out of the pool, for code under test that **chooses** a port at
/// run time instead of being handed one: the supervisor's backend port, taken from the window
/// after the derived one when that lingers (`supervisor::backend_port`), in a test that claimed no
/// block of its own ([`claim_gateway_block`]). `true` when `port` lies outside the pool, or inside
/// a slice this process holds and no draw has handed out; the port is then marked, so no later
/// draw hands it out either. `false` for a port another test of this process holds or has drawn
/// and not bound yet, or one in a slice another process holds, which binding would take from it.
pub(crate) fn reserve_exact(port: u16) -> bool {
    !in_pool(port) || (POOL.holds(slice_of(port)) && POOL.mark_taken(port))
}
