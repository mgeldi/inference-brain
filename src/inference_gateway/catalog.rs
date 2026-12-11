//! Building the gateway from the catalog, and telling the operator where it stands.
//!
//! `with_catalog` is the daemon's door: the four `[settings]` numbers (body, dwell, switch
//! rate limit, switch host-call deadline), the routing word (`gateway_routing`) and the head
//! policy `auth` the daemon prepared from the keyring token, applied over the constants of
//! [`super::limits`]. The daemon builds a
//! [`GatewayCatalog`] from its config and the token — the gateway (L3) reads no config module
//! (the seam, R-3).
//!
//! `dto` answers the question the local read `GET /gateway` asks: where the public port
//! stands (the listener that serves the model, else the one of the lowest port), and how it guards itself — the auth mode and
//! whether the bind reaches beyond this machine. **Never the token**: the read is the
//! operator's fact; the secret stays in the keyring and in memory (`auth`). Takes the
//! `listeners` leaf for one statement, asks no DNS (the exposure is the name the plan bound).

use super::auth::is_loopback_bind;
use super::error::ListenError;
use super::limits::Limits;
use super::retire::shown_port;
use super::{Auth, GatewayHost, GatewayPorts};
use crate::config::GatewayRouting;
use crate::hibernation::Hibernation;
use crate::protocol::gateway::GatewayDto;
use crate::sync::LockExt;
use crate::telemetry::EventLog;
use crate::units::Port;
use std::sync::{Arc, Mutex};

/// The catalog's words for one gateway, read by the daemon and handed over: the settings'
/// numbers and the prepared head policy.
pub(crate) struct GatewayCatalog {
    pub max_body_mib: u64,
    pub switch_dwell_secs: u64,
    pub switch_max_per_minute: u64,
    pub switch_deadline_secs: u64,
    pub routing: GatewayRouting,
    pub auth: Arc<Auth>,
}

impl GatewayPorts {
    /// The catalog's gateway: bodies of up to `catalog.max_body_mib` MiB
    /// (`[settings].gateway_max_body_mib`), a switch dwell of `catalog.switch_dwell_secs`
    /// (`[settings].gateway_switch_dwell_secs`, `0` is no dwell), a switch rate limit of
    /// `catalog.switch_max_per_minute` (`[settings].gateway_switch_max_per_minute`, `0` is no
    /// limit), a host-call deadline of `catalog.switch_deadline_secs`
    /// (`[settings].gateway_switch_deadline_secs`), the routing word `catalog.routing`
    /// (`[settings].gateway_routing`: `route` switches for a name the port does not answer for,
    /// `fixed` refuses it, `loaded` serves it with the model that runs), and the head policy
    /// `catalog.auth`
    /// (`[settings].gateway_auth`: the bearer token every peer must present, the
    /// `Host`/`Origin` rule, and the publish rule for a non-loopback bind). The rest are the
    /// constants of [`super::limits`]. `events` is the daemon's event log; `host` is kept weakly.
    pub(crate) fn with_catalog<H: GatewayHost + 'static>(
        host: &Arc<H>,
        events: Arc<Mutex<EventLog>>,
        admission: Hibernation,
        catalog: &GatewayCatalog,
    ) -> Result<Arc<Self>, ListenError> {
        let bytes =
            usize::try_from(catalog.max_body_mib.saturating_mul(1024 * 1024)).unwrap_or(usize::MAX);
        let limits = Limits::from_catalog(
            bytes,
            catalog.switch_dwell_secs,
            catalog.switch_max_per_minute,
            catalog.switch_deadline_secs,
        )
        .with_routing(catalog.routing);
        GatewayPorts::build(host, events, admission, limits, Arc::clone(&catalog.auth))
    }

    /// A gateway that applies `limits` and the head policy `auth`: the fixtures of the token
    /// and of the switch rate limit build through here.
    #[cfg(all(test, unix))]
    pub(crate) fn with_auth<H: GatewayHost + 'static>(
        host: &Arc<H>,
        events: Arc<Mutex<EventLog>>,
        admission: Hibernation,
        limits: Limits,
        auth: Arc<Auth>,
    ) -> Result<Arc<Self>, ListenError> {
        GatewayPorts::build(host, events, admission, limits, auth)
    }

    /// The head policy of the port, for the one route that changes it: `POST /gateway/token`
    /// swaps the token the keyring holds now into it.
    pub(crate) fn auth(&self) -> Arc<Auth> {
        Arc::clone(&self.auth)
    }

    pub(crate) fn routing(&self) -> crate::config::GatewayRouting {
        self.limits.routing
    }

    /// The `GET /gateway` document, from the gateway's own state: address, port, mode,
    /// exposure. No token, in any shape. The port named is `serving` — the port of the model that
    /// runs, or the catalog's default — when it listens, else the lowest one (`retire::shown_port`).
    pub(crate) fn dto(&self, serving: Option<Port>) -> GatewayDto {
        let shown = shown_port(&self.listening_ports(), serving);
        let listeners = self.listeners.lock_recover();
        let first = shown.and_then(|port| listeners.get(&port).map(|listener| (port, listener)));
        GatewayDto {
            listening: !listeners.is_empty(),
            address: first.map_or(String::new(), |(_, l)| l.host.clone()),
            port: first.map_or(0, |(port, _)| port.get()),
            auth: self.auth.dto_word(),
            lan_exposed: listeners.values().any(|l| !is_loopback_bind(&l.host)),
        }
    }
}
