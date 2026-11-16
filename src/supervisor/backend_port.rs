//! Settling the loopback port an engine listens on behind the gateway, after the model it replaces
//! has stopped.
//!
//! The port derived from the public one (`inference_gateway::private_port`) is the first choice.
//! The kernel can keep it unbindable for about a minute after the engine that held it is gone:
//! connections the engine closed first (every poll and call of ours sends `Connection: close`) or
//! died holding linger on it, and Linux lets a bind pass them only when the binder carries the
//! same reuse flag as the listener that left them. Engines differ (upstream NInfer listens with
//! `SO_REUSEPORT` only, llama.cpp and the Python servers with `SO_REUSEADDR`), so the launch does not
//! guess a flag: a port is **free** when a bind with no reuse flag passes
//! (`inference_gateway::bind_exclusively`), the strictest bind any engine can make.
//!
//! A port is passed over only when nothing answers on it. A first choice that does not bind and
//! refuses a connection is lingering: after [`LINGER_PATIENCE`] the launch takes the first free
//! port of the [`WINDOW`] after it. A port something answers on is refused as it always was
//! (`PortUnavailable`): an engine that did not die never gets a second one beside it. The settled
//! port is told to the gate (`Hibernation::serve_from`), which the gateway reads, and is the port
//! the launch's status reports.
//!
//! The window is not free for the taking: a candidate `c` is the derived backend port of the public
//! port `c - 10000`, so a daemon that serves there (a second daemon on the host, say a scratch
//! home) owns it, and its engine may not be listening yet. A candidate whose public port answers a
//! connection is passed over too ([`first_free_after`]).
//!
//! A port is judged by one connect at most per decision, never one per recheck: a foreign
//! listener on a first choice sees the first probe and the one that closes the wait, and the
//! rechecks between them are binds ([`bound_within`]).
//!
//! Start at [`Supervisor::settle_backend_port`], called after the old model has stopped and before
//! the new one spawns; [`refuse_answered`] is the check made before the stop. A supervisor with
//! no gateway has no derived port: its engine listens where the command says, and the check of
//! `start.rs` stays the only one. Written against Linux's table of kernel facts. On Windows
//! nothing changes: the bind is as strict as the standard library's was, and the probe connection
//! counts a timeout as an answer, so a port that does not bind is refused as before unless the host
//! refuses a connection within [`ANSWER_TIMEOUT`]; this is not qualified on Windows.

use super::start::{PORT_PATIENCE, PORT_RECHECK};
use super::{Supervisor, SupervisorError};
use crate::inference_gateway::{bind_exclusively, public_port_of};
use crate::launch::plan::LaunchPlan;
use crate::units::Port;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// How long a first choice may keep refusing a bind while nothing answers on it before the launch
/// moves on. A bound copy of a socket in a process another thread forked is gone by then.
const LINGER_PATIENCE: Duration = Duration::from_millis(150);
/// How long the probe connection to a port that does not bind waits for an answer. A timeout counts
/// as an answer: a host that does not refuse quickly keeps the refusal it always gave.
const ANSWER_TIMEOUT: Duration = Duration::from_millis(250);
/// How many ports after the first choice a launch may take instead.
pub(super) const WINDOW: u16 = 31;

/// What a port looks like to a launch that wants to listen on it.
#[derive(Debug)]
pub(super) enum Standing {
    /// A bind with no reuse flag passes: nothing holds the port and nothing lingers on it.
    Free,
    /// The bind meets `EADDRINUSE` and a connection is refused: only the remains of connections
    /// hold it, or a bound copy of a socket that is about to close.
    Lingering(io::Error),
    /// The bind meets `EADDRINUSE` and something accepts a connection (or does not say no in time).
    /// The error is the bind's, for the refusal's words.
    Answered(io::Error),
}

/// Whether something answers a connection to `port` on the loopback: a timeout counts as an
/// answer (a host that does not refuse quickly keeps the refusal it always gave), and only a
/// refusal says nobody is there. One connection, which a foreign listener sees.
fn answers(port: Port) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port.get()));
    !matches!(
        TcpStream::connect_timeout(&address, ANSWER_TIMEOUT),
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused
    )
}

/// How `port` stands: one bind, and one connection when the bind meets `EADDRINUSE`. An error is
/// a bind that failed for another reason than the port being in use (a port the user may not
/// bind, an address the host does not have).
pub(super) fn standing(port: Port) -> Result<Standing, io::Error> {
    let in_use = match bind_exclusively(port) {
        Ok(()) => return Ok(Standing::Free),
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => error,
        Err(error) => return Err(error),
    };
    Ok(if answers(port) {
        Standing::Answered(in_use)
    } else {
        Standing::Lingering(in_use)
    })
}

/// Binds `port` until it binds or `patience` has passed: `Ok(true)` when it did. Binds only, so
/// that whatever holds the port is not connected to once per recheck. An error is a bind that
/// failed for another reason than the port being in use.
fn bound_within(port: Port, patience: Duration) -> Result<bool, io::Error> {
    let deadline = Instant::now() + patience;
    loop {
        match bind_exclusively(port) {
            Ok(()) => return Ok(true),
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
                if Instant::now() >= deadline {
                    return Ok(false);
                }
                std::thread::sleep(PORT_RECHECK);
            }
            Err(error) => return Err(error),
        }
    }
}

fn unavailable(model: &str, port: Port, source: io::Error) -> SupervisorError {
    SupervisorError::PortUnavailable {
        model: model.to_owned(),
        port,
        source,
    }
}

/// How long [`wait_for_first_choice`] waits for a port before it decides about it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Patience {
    /// A port that refuses a bind and a connection is passed over after this long.
    pub(super) lingering: Duration,
    /// A port something answers on is refused after this long.
    pub(super) answered: Duration,
}

impl Patience {
    /// What a launch waits: [`LINGER_PATIENCE`] and [`PORT_PATIENCE`].
    pub(super) const LAUNCH: Self = Self {
        lingering: LINGER_PATIENCE,
        answered: PORT_PATIENCE,
    };
}

/// How `port` stands once the wait for it is over. One probe decides which patience applies
/// (a bind and at most one connection); the rest of the wait is binds, which only a bind that
/// passes cuts short; a port that still does not bind is judged once more, which is the last
/// connection a foreign listener sees.
fn standing_after_waiting(port: Port, patience: Patience) -> Result<Standing, io::Error> {
    let wait = match standing(port)? {
        Standing::Free => return Ok(Standing::Free),
        Standing::Lingering(_) => patience.lingering,
        Standing::Answered(_) => patience.answered,
    };
    if bound_within(port, wait)? {
        return Ok(Standing::Free);
    }
    standing(port)
}

/// Refuses the launch of `model` when something answers on `port`, after waiting [`PORT_PATIENCE`]
/// for it to stop. A port that is only lingering is not refused here: the launch passes it over
/// once the old model is gone ([`Supervisor::settle_backend_port`]).
pub(super) fn refuse_answered(model: &str, port: Port) -> Result<(), SupervisorError> {
    refuse_answered_within(model, port, PORT_PATIENCE)
}

/// [`refuse_answered`] with the patience a caller names.
pub(super) fn refuse_answered_within(
    model: &str,
    port: Port,
    patience: Duration,
) -> Result<(), SupervisorError> {
    let patience = Patience {
        lingering: Duration::ZERO,
        answered: patience,
    };
    match standing_after_waiting(port, patience) {
        Ok(Standing::Free | Standing::Lingering(_)) => Ok(()),
        Ok(Standing::Answered(source)) | Err(source) => Err(unavailable(model, port, source)),
    }
}

/// Waits for `first` to bind. `Ok(None)` is a port that binds; `Ok(Some(error))` one that stayed
/// lingering for `patience.lingering`, with the bind's error. A port something answers on is
/// waited for up to `patience.answered` and then refused.
pub(super) fn wait_for_first_choice(
    model: &str,
    first: Port,
    patience: Patience,
) -> Result<Option<io::Error>, SupervisorError> {
    match standing_after_waiting(first, patience) {
        Ok(Standing::Free) => Ok(None),
        Ok(Standing::Lingering(error)) => Ok(Some(error)),
        Ok(Standing::Answered(source)) | Err(source) => Err(unavailable(model, first, source)),
    }
}

impl Supervisor {
    /// The port the engine of this launch listens on, settled now that the old model is gone: the
    /// derived `first_choice` when it binds, else the first free port of the window after it, and
    /// told to the gate so that the gateway forwards there. Without a gateway the engine listens
    /// where its command says and `first_choice` comes back untouched.
    ///
    /// A first choice something answers on is refused, as it was at admission; a window with no
    /// free port is refused naming the first choice and its bind error.
    pub(super) fn settle_backend_port(
        &self,
        plan: &LaunchPlan,
        first_choice: Port,
    ) -> Result<Port, SupervisorError> {
        if !self.sleep.has_gateway() {
            return Ok(first_choice);
        }
        let model = plan.built().model_key.as_str();
        let kept = [
            self.config.settings.default_port,
            self.config.settings.approval_port,
        ];
        let port = match wait_for_first_choice(model, first_choice, Patience::LAUNCH)? {
            None => first_choice,
            Some(lingering) => pass_over(
                model,
                first_choice,
                &kept,
                &|port| self.takeable(port),
                lingering,
            )?,
        };
        self.sleep.serve_from(port);
        Ok(port)
    }

    /// Whether this supervisor lets a launch take `port` beyond the rules of the product, which
    /// are all in [`first_free_after`]: always, in a daemon.
    #[cfg(not(all(test, unix)))]
    fn takeable(&self, _port: Port) -> bool {
        true
    }

    /// The same, in a test build, whose tests share the loopback with ports other tests draw before
    /// anything binds them: a supervisor takes what a test named for it
    /// ([`Self::take_backend_ports_from_for_test`]), else only a port no draw of the pool handed
    /// out (`testkit::reserve_exact`). The rules of the product, which `first_free_after` applies
    /// before it asks, hold either way.
    #[cfg(all(test, unix))]
    fn takeable(&self, port: Port) -> bool {
        match &self.port_filter {
            Some(filter) => (filter.0)(port),
            None => crate::testkit::reserve_exact(port.get()),
        }
    }

    /// Holds the window of this supervisor to the ports `takeable` names: a test that moves an
    /// engine and asserts where it lands claims a block of its own (`testkit::claim_gateway_block`)
    /// and names it here.
    #[cfg(all(test, unix))]
    pub(crate) fn take_backend_ports_from_for_test(
        &mut self,
        takeable: impl Fn(Port) -> bool + Send + Sync + 'static,
    ) {
        self.port_filter = Some(PortFilter(std::sync::Arc::new(takeable)));
    }
}

/// What a test lets its supervisor take out of the window.
#[cfg(all(test, unix))]
pub(super) struct PortFilter(std::sync::Arc<dyn Fn(Port) -> bool + Send + Sync>);

#[cfg(all(test, unix))]
impl std::fmt::Debug for PortFilter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PortFilter(..)")
    }
}

/// The first free port of the window after `first`, skipping `kept` (the ports the catalog gives
/// out itself: the default public port and the approval sidecar's) and what `takeable` refuses,
/// or the refusal of `first` that names its bind error `lingering`.
pub(super) fn pass_over(
    model: &str,
    first: Port,
    kept: &[Port],
    takeable: &dyn Fn(Port) -> bool,
    lingering: io::Error,
) -> Result<Port, SupervisorError> {
    first_free_after(first, kept, takeable).ok_or_else(|| unavailable(model, first, lingering))
}

/// Whether `candidate` is the derived backend port of a public port that answers a connection: a
/// daemon of its own serves there, and `candidate` is the place of its engine, which may not be
/// listening yet.
fn belongs_to_another_daemon(candidate: Port) -> bool {
    public_port_of(candidate).is_some_and(answers)
}

/// The first port of the window after `first` that is not in `kept`, binds with no reuse flag, is
/// not the engine port of another daemon's public port ([`belongs_to_another_daemon`]) and that
/// `takeable` lets the caller have.
pub(super) fn first_free_after(
    first: Port,
    kept: &[Port],
    takeable: &dyn Fn(Port) -> bool,
) -> Option<Port> {
    (1..=WINDOW)
        .filter_map(|step| first.get().checked_add(step).map(Port::from))
        .filter(|candidate| !kept.contains(candidate))
        .find(|candidate| {
            bind_exclusively(*candidate).is_ok()
                && !belongs_to_another_daemon(*candidate)
                && takeable(*candidate)
        })
}
