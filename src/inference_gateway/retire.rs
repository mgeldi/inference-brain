//! The public listeners a port change leaves behind, and the one listener the operator is shown.
//!
//! A launch binds the public port its plan names (`ensure_listen`); a catalog whose
//! `[settings].default_port` moved binds the new number at the next start of a model. Before
//! this module the listener of the old number stayed in the map for the daemon's whole life,
//! answering 503 `model_not_loaded` to every request, and the `GET /gateway` read named the
//! lowest port it held — the old one — so the window kept showing and copying an address that
//! served nothing (WIN-219). [`GatewayPorts::retire_except`] closes every listener but the ones
//! a caller keeps once the new one stands, and [`shown_port`] is the rule of the read: the port
//! that serves the model, else the lowest one that listens.
//!
//! The `listeners` map is a leaf: the stale entries are taken out in one statement, and the
//! retire of each (an abort and a wait for its socket to close) runs with the map let go.
//! Established connections of a retired listener keep running, as at every retire.

use super::{GatewayPorts, PublicListener};
use crate::sync::LockExt;
use crate::units::Port;

impl GatewayPorts {
    /// Closes every public listener whose port is not in `keep`: the caller has just made the
    /// ports it keeps listen. Callers are serialised by the lifecycle lock, as `ensure_host`'s.
    pub(crate) fn retire_except(&self, keep: &[Port]) {
        let stale: Vec<(Port, PublicListener)> = {
            let mut listeners = self.listeners.lock_recover();
            stale_ports(listeners.keys().copied(), keep)
                .into_iter()
                .filter_map(|port| listeners.remove(&port).map(|listener| (port, listener)))
                .collect()
        };
        for (port, listener) in stale {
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

/// The ports of `listening` that are not in `keep`, in the order they came.
fn stale_ports(listening: impl IntoIterator<Item = Port>, keep: &[Port]) -> Vec<Port> {
    listening
        .into_iter()
        .filter(|port| !keep.contains(port))
        .collect()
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
    /// listener of 8081 is the stale one; a port the caller keeps never is.
    #[test]
    fn the_listener_of_the_old_port_is_the_stale_one() {
        assert_eq!(
            stale_ports(ports(&[8081, 8082]), &ports(&[8082, 8082])),
            ports(&[8081])
        );
        assert_eq!(
            stale_ports(ports(&[8081, 9000]), &ports(&[9000, 8081])),
            Vec::<Port>::new(),
            "a row's own port and the default port both stay"
        );
        assert_eq!(stale_ports(ports(&[]), &ports(&[8081])), Vec::<Port>::new());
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
