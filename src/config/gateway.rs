//! The gateway settings of `[settings]`: the words the public inference port is run with.
//!
//! `gateway_auth` names how the port guards itself — `token` (the default) demands the bearer
//! token from every peer, `off` opens the port and is honoured for a loopback bind only
//! (LAN exposure is explicit). `gateway_allowed_hosts` lists the names a `Host` (or an
//! `Origin`) may carry beside the bound host and the loopback names — the DNS-rebinding rule of
//! R-M3-39. `gateway_switch_max_per_minute` is the routed-switch rate limit of R-M3-38: the
//! switches one gateway may start in a minute, `0` for no limit. `gateway_routing` names whether a
//! request that names a model other than the one that runs may switch to it (`route`, the
//! default), is refused (`fixed`), or is served by the model that runs under whatever name it
//! carries (`loaded`).
//!
//! The words are parsed here, at the catalog's edge (style rule 9); the gateway (L3) receives
//! the values over the daemon, not by reading this module.

use std::fmt;
use std::str::FromStr;

/// `[settings].gateway_auth`: how the public inference port guards itself. The default is
/// `Token` — a port that answers whoever can reach its host is a port with a token.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum GatewayAuth {
    /// Every peer of the public port presents the bearer token (R-8, loopback included).
    #[default]
    Token,
    /// No token is demanded. Honoured for a loopback bind only: a non-loopback bind of an open
    /// port is published nowhere, and the gateway refuses the bind by name.
    Off,
}

/// `[settings].gateway_routing`: what the public inference port does with a request that names a
/// model other than the one that runs. The default is `Route`, which is how the port has always
/// answered such a request. `Fixed` and `Loaded` both keep the model that runs where it is; they
/// differ in what the name then gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum GatewayRouting {
    /// The name is a switch: the endpoint moves to the model it names (a family name takes the
    /// family's preferred member while a stranger runs), within the dwell, the backoff and the
    /// rate limit.
    #[default]
    Route,
    /// The port serves the model that runs and nothing else. A name of another model of the
    /// catalog is answered 409 `model_not_served`, and nothing is stopped or started for it.
    Fixed,
    /// The port serves the model that runs, or the sleeping one the launch gate would wake, for
    /// **any** name: a key, an alias, a served id, a role, a name of another model of the catalog
    /// and a name the catalog does not have. Nothing is switched, fenced or refused because of the
    /// name, and the body the backend gets names the id the model that runs serves. The way a
    /// single-model server answers, for a client that takes its model name from somewhere else.
    Loaded,
}

/// `[settings].gateway_switch_max_per_minute`: the routed switches one gateway may start in a
/// minute, unless the catalog says otherwise. `0` is no limit. Six is the floor of the
/// throughput rule of `docs/operation.md`: a port that flips models faster is the ping-pong the
/// dwell and the backoff exist to keep off the card.
pub(crate) const DEFAULT_GATEWAY_SWITCH_MAX_PER_MINUTE: u64 = 6;

/// The word a catalog wrote that is not one of the two of `gateway_auth`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnknownGatewayAuthWord;

impl FromStr for GatewayAuth {
    type Err = UnknownGatewayAuthWord;

    fn from_str(word: &str) -> Result<Self, Self::Err> {
        match word {
            "token" => Ok(Self::Token),
            "off" => Ok(Self::Off),
            _ => Err(UnknownGatewayAuthWord),
        }
    }
}

/// The word a catalog wrote that is not one of the three of `gateway_routing`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnknownGatewayRoutingWord;

impl FromStr for GatewayRouting {
    type Err = UnknownGatewayRoutingWord;

    fn from_str(word: &str) -> Result<Self, Self::Err> {
        match word {
            "route" => Ok(Self::Route),
            "fixed" => Ok(Self::Fixed),
            "loaded" => Ok(Self::Loaded),
            _ => Err(UnknownGatewayRoutingWord),
        }
    }
}

impl fmt::Display for GatewayRouting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Route => "route",
            Self::Fixed => "fixed",
            Self::Loaded => "loaded",
        })
    }
}

impl fmt::Display for GatewayAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Token => "token",
            Self::Off => "off",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_auth_words_parse_and_nothing_else_is_a_word() {
        assert_eq!("token".parse(), Ok(GatewayAuth::Token));
        assert_eq!("off".parse(), Ok(GatewayAuth::Off));
        for word in ["", "Token", "OFF", "off ", "no-auth", "tokens"] {
            assert_eq!(
                word.parse::<GatewayAuth>(),
                Err(UnknownGatewayAuthWord),
                "{word:?} is not a word"
            );
        }
        assert_eq!(GatewayAuth::default(), GatewayAuth::Token);
        assert_eq!(GatewayAuth::Token.to_string(), "token");
        assert_eq!(GatewayAuth::Off.to_string(), "off");
    }

    #[test]
    fn the_routing_words_parse_and_nothing_else_is_a_word() {
        assert_eq!("route".parse(), Ok(GatewayRouting::Route));
        assert_eq!("fixed".parse(), Ok(GatewayRouting::Fixed));
        for word in ["", "Route", "FIXED", "fixed ", "pinned", "routes"] {
            assert_eq!(
                word.parse::<GatewayRouting>(),
                Err(UnknownGatewayRoutingWord),
                "{word:?} is not a word"
            );
        }
        assert_eq!(GatewayRouting::default(), GatewayRouting::Route);
        assert_eq!(GatewayRouting::Route.to_string(), "route");
        assert_eq!(GatewayRouting::Fixed.to_string(), "fixed");
    }
}
