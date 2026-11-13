//! The public listeners a port change leaves behind, and the one listener the operator is shown.
//!
//! A launch binds the public port its plan names (`ensure_listen`); a catalog whose
//! `[settings].default_port` moved binds the new number at the next start of a model. Before
//! this module the listener of the old number stayed in the map for the daemon's whole life,
//! answering 503 `model_not_loaded` to every request, and the `GET /gateway` read named the
//! lowest port it held — the old one — so the window kept showing and copying an address that
//! served nothing (WIN-219). Once the new one stands, the listener of the default port the
//! catalog named before is closed ([`replaced_default`], [`GatewayPorts::retire_port`]): only
//! that one. A port a launch asked for itself (`ib launch --port`) is no default and keeps its
//! listener, so a client of it is still answered, or routed to the model it names. [`shown_port`]
//! is the rule of the read: the port that serves the model, else the lowest one that listens.
//!
//! The `listeners` map is a leaf: the stale entries are taken out in one statement, and the
//! retire of each (an abort and a wait for its socket to close) runs with the map let go.
//! Established connections of a retired listener keep running, as at every retire.

use super::{GatewayPorts, PublicListener};
use crate::sync::LockExt;
use crate::units::Port;

impl GatewayPorts {
    /// Closes the public listener of `port`, if one listens there. Callers are serialised by the
    /// lifecycle lock, as `ensure_host`'s.
    pub(crate) fn retire_port(&self, port: Port) {
        let stale: Option<PublicListener> = self.listeners.lock_recover().remove(&port);
        if let Some(listener) = stale {
            // The host it served is not needed: nothing is put back on a port nobody keeps.
            self.retire(port, listener);
        }
    }

    /// The public ports that listen now, lowest first.
    pub(super) fn listening_ports(&self) -> Vec<Port> {
        let mut ports: Vec<Port> = self.listeners.lock_recover().keys().copied().collect();
        ports.sort_unstable();
        ports
    }
}

/// The listener a launch on `launch` leaves stale: `previous`, the default port the public port
/// last listened for, once the catalog names `default` instead and the launch does not listen
/// there. Any other port stays.
pub(crate) fn replaced_default(previous: Port, default: Port, launch: Port) -> Option<Port> {
    Some(previous).filter(|old| *old != default && *old != launch)
}

/// The port the `GET /gateway` read names: `serving` (the port of the model that runs, or the
/// catalog's default port) when it listens, else the lowest port that does, else none.
pub(super) fn shown_port(listening: &[Port], serving: Option<Port>) -> Option<Port> {
    serving
        .filter(|port| listening.contains(port))
        .or_else(|| listening.iter().min().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ports(numbers: &[u16]) -> Vec<Port> {
        numbers.iter().copied().map(Port::from).collect()
    }

    /// WIN-219: after the default port moved from 8081 to 8082 and a model started on 8082, the
    /// listener of 8081 is the stale one. A port a launch asked for itself is no default: a model
    /// started on 8081 while another listens on its own 9000 closes nothing, and 9000 stays.
    #[test]
    fn only_the_listener_of_the_replaced_default_port_is_stale() {
        let port = Port::from;
        assert_eq!(
            replaced_default(port(8081), port(8082), port(8082)),
            Some(port(8081))
        );
        assert_eq!(
            replaced_default(port(8081), port(8082), port(9000)),
            Some(port(8081)),
            "a launch on its own port closes the old default too"
        );
        assert_eq!(
            replaced_default(port(8081), port(8081), port(8081)),
            None,
            "an unchanged default closes nothing, so a row's own port 9000 stays"
        );
        assert_eq!(
            replaced_default(port(8081), port(8082), port(8081)),
            None,
            "the port this launch listens on stays"
        );
    }

    /// The read names the port that serves the model, not the lowest one: a window that copies
    /// the address copies the one the model answers on.
    #[test]
    fn the_read_names_the_serving_port_before_the_lowest() {
        let listening = ports(&[8081, 8082]);
        assert_eq!(
            shown_port(&listening, Some(Port::from(8082))),
            Some(Port::from(8082))
        );
        assert_eq!(
            shown_port(&listening, Some(Port::from(9000))),
            Some(Port::from(8081)),
            "a port that does not listen is not named"
        );
        assert_eq!(shown_port(&listening, None), Some(Port::from(8081)));
        assert_eq!(shown_port(&[], Some(Port::from(8081))), None);
    }
}
