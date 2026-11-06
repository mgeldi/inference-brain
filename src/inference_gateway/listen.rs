//! The half of a listen that comes after the bind: the state a listen settles before a socket
//! moves, the replacing of the previous listener, the putting-back of a listener a failed bind
//! replaced, and (in test builds) the hand-over of a listener that already stands.
//! `ensure_host`, the resolution and the bind itself are in `inference_gateway`; `bind.rs` holds
//! the bind's two steps.
//!
//! Start at [`GatewayPorts::replace_listener`], the one path that `ensure_host` and the test-only
//! `serve_on` both end in. The lock order and the publish rule (D-003, BC-11, M-12) are the
//! parent's: the `listeners` map is a leaf taken for one statement, never held across a bind, the
//! retire of a task, DNS, disk or an `.await`.

use super::GatewayPorts;
use super::ListenError;
use super::PublicListener;
use super::private_port;
use crate::sync::LockExt;
use crate::units::Port;
use std::net::{SocketAddr, TcpListener};

/// The state of one listen between the retire of the previous listener and the hand-over of the
/// new one: what [`GatewayPorts::take_over`] derived, resolved and retired, and whose `previous` a
/// failed bind puts back.
pub(super) struct TakeOver {
    pub(super) public: Port,
    pub(super) private: Port,
    pub(super) host: String,
    pub(super) addresses: Vec<SocketAddr>,
    /// The host of the listener this retired, when there was one.
    pub(super) previous: Option<String>,
}

impl GatewayPorts {
    /// Makes the listener that `listen` produces the one that serves `public` on `host`: the
    /// previous listener is retired first ([`Self::take_over`]), and a `listen` that fails puts
    /// it back ([`Self::put_back`]) and answers its own error. `Ok` is the backend port the
    /// listener forwards to. `ensure_host` and `serve_on` (test builds) both end here, so a
    /// listener that fails to stand never leaves the port without the one it replaced.
    pub(super) fn replace_listener(
        &self,
        public: Port,
        host: &str,
        listen: impl FnOnce(&TakeOver) -> Result<PublicListener, ListenError>,
    ) -> Result<Port, ListenError> {
        let Some(taken) = self.take_over(public, host)? else {
            return private_port(public);
        };
        match listen(&taken) {
            Ok(listener) => {
                self.track(public, listener);
                Ok(taken.private)
            }
            Err(error) => Err(self.put_back(&taken, error)),
        }
    }

    /// The hand-over of a listener that already stands on `host` at `public`: what
    /// [`Self::ensure_host`] does after its bind, with the bind left to the caller.
    ///
    /// **Test builds only.** The daemon has no listener of its own to hand over, so its one path
    /// is `ensure_host`, which binds and serves; this entry is for a test that bound the port at
    /// the kernel's own number and names it only once it is bound. What it shares with
    /// `ensure_host` is production code: [`Self::replace_listener`] (the retire, the put-back
    /// and the tracking), [`Self::take_over`] and [`Self::attach`]. `listener` must stand on
    /// `public` at an address `host` resolves to, which is what the publish rule (D-003) read;
    /// any other listener is refused as a failed bind, with the previous listener put back.
    #[cfg(all(test, unix))]
    pub(crate) fn serve_on(
        &self,
        listener: TcpListener,
        host: &str,
        public: Port,
    ) -> Result<Port, ListenError> {
        self.replace_listener(public, host, |taken| {
            stands_on(&listener, host, public, &taken.addresses)?;
            self.attach(listener, &taken.host, public, taken.private)
        })
    }
    /// Everything a listen for `public` on `host` needs before a listener is put in place: the
    /// backend port derived from it, the addresses the bind resolves with the publish rule read
    /// on them, and the host of the listener this retires. `Ok(None)` says `public` already
    /// listens on `host`, so there is nothing to replace.
    fn take_over(&self, public: Port, host: &str) -> Result<Option<TakeOver>, ListenError> {
        let private = private_port(public)?;
        if self.already_listening(public, private, host)? {
            return Ok(None);
        }
        // Resolution and the publish rule (D-003, BC-11, M-12), before the old listener moves.
        let addresses = super::bind::resolve_public_host(host, public)?;
        self.publishable(host, &addresses)?;
        let previous = self.listeners.lock_recover().remove(&public);
        Ok(Some(TakeOver {
            public,
            private,
            host: host.to_owned(),
            addresses,
            previous: previous.map(|previous| self.retire(public, previous)),
        }))
    }
    /// A bind that failed puts the previous listener back on the host it served, and the caller
    /// gets the bind's own error; a restore that failed too is `RestoreFailed`.
    fn put_back(&self, taken: &TakeOver, error: ListenError) -> ListenError {
        let Some(previous_host) = taken
            .previous
            .as_ref()
            .filter(|previous| **previous != taken.host)
        else {
            return error;
        };
        match self.restore_previous(previous_host, taken.public, taken.private) {
            Ok(()) => error,
            Err(restore) => ListenError::RestoreFailed {
                error: Box::new(error),
                restore: Box::new(restore),
            },
        }
    }
    /// The listener that stands, made into the accept task of `public`: nonblocking, registered
    /// on the runtime. Both paths hand it one — `bind_public` the listener it bound,
    /// `serve_on` the listener its caller bound.
    pub(super) fn attach(
        &self,
        listener: TcpListener,
        host: &str,
        public: Port,
        private: Port,
    ) -> Result<PublicListener, ListenError> {
        listener
            .set_nonblocking(true)
            .map_err(ListenError::NonBlocking)?;
        let task = self.spawn_listener(listener, public, private, host)?;
        Ok(PublicListener {
            host: host.into(),
            private,
            task,
        })
    }
}

/// Whether `listener` stands on `public` at one of `addresses`, the addresses the publish rule
/// read: a listener bound anywhere else would serve an address the rule never saw (a world bind
/// handed over as a loopback one). A listener that does not is a bind that failed.
#[cfg(all(test, unix))]
fn stands_on(
    listener: &TcpListener,
    host: &str,
    public: Port,
    addresses: &[SocketAddr],
) -> Result<(), ListenError> {
    let refused = |source: std::io::Error| ListenError::Bind {
        host: host.to_owned(),
        public,
        source,
    };
    let local = listener.local_addr().map_err(refused)?;
    if local.port() == public.get() && addresses.iter().any(|address| address.ip() == local.ip()) {
        return Ok(());
    }
    Err(refused(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        format!("the listener stands on {local}, not on {host}:{public}"),
    )))
}
