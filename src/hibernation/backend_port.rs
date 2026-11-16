//! The loopback port the engine of the current launch listens on, carried by the gate.
//!
//! The gateway used to derive that port from the public one (`inference_gateway::private_port`).
//! A launch now settles it after the old model has stopped (`supervisor::backend_port`): the
//! derived port is the first choice, and a port that a stopped engine's lingering connections
//! still hold is passed over. The gate is what the gateway already asks per request, so the port
//! rides it: the launch writes it with [`Hibernation::serve_from`], once the old model is gone
//! and before the new one spawns, and a forward reads it with [`Hibernation::backend_port`].
//!
//! The value belongs to the launch that wrote it and is kept across `loading` and `block`: a
//! launch writes it after its stop, and the next one overwrites it. Every forward reads it, and
//! not every forward holds a permit: an inference request of an earlier launch fails its
//! `is_current()` check before it dispatches, but a request without a permit (the routes that do
//! not run the model, which `unavailable_reply` lets through while a model is `Loading` or
//! `Waking`) forwards to whatever is stored. Between the stop and `serve_from` that is the port of
//! the launch before, and while a model wakes it is the port of the launch before the sleep, which
//! another process may hold by then: the request is refused when nothing listens on that port and
//! answered by whoever does. One lock, the gate's `State`, taken for one statement.

use super::{Hibernation, State};
use crate::sync::LockExt;
use crate::units::Port;

impl Hibernation {
    /// The launch that is about to spawn listens on `port`: what [`Self::backend_port`] answers
    /// from now on.
    pub(crate) fn serve_from(&self, port: Port) {
        self.shared.lock_recover().backend_port = Some(port);
    }

    /// The port the engine behind `public` listens on, when a launch settled one and the
    /// remembered target stands on `public` (the rule of `refusal`); `None` leaves the
    /// caller to the port derived from `public`.
    pub(crate) fn backend_port(&self, public: Port) -> Option<Port> {
        standing_on(&self.shared.lock_recover(), public)
    }
}

/// The settled port of `state`, for the target that stands on `public`.
fn standing_on(state: &State, public: Port) -> Option<Port> {
    state
        .target
        .as_ref()
        .filter(|target| target.public_port == public)
        .and(state.backend_port)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, remembered_target};
    use super::*;

    #[test]
    fn nothing_settled_leaves_the_derived_port() {
        let (state, _) = fixture();
        assert_eq!(state.backend_port(Port::from(8081)), None);
    }

    #[test]
    fn a_settled_port_is_the_targets_endpoint_only() {
        let (state, _) = fixture();
        state.serve_from(Port::from(18082));

        assert_eq!(
            state.backend_port(Port::from(8081)),
            Some(Port::from(18082))
        );
        assert_eq!(state.backend_port(Port::from(9000)), None);
    }

    #[test]
    fn a_new_launch_and_a_stop_keep_the_port_for_the_launch_that_serves_next() {
        let (state, _) = fixture();
        state.serve_from(Port::from(18082));

        state.loading(remembered_target());
        assert_eq!(
            state.backend_port(Port::from(8081)),
            Some(Port::from(18082))
        );
        state.block(
            super::super::Phase::Stopped,
            super::super::BlockReason::ManuallyUnloaded,
            true,
        );
        assert_eq!(
            state.backend_port(Port::from(8081)),
            None,
            "a cleared target stands on no endpoint"
        );
    }
}
