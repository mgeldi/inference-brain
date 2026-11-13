//! Who may ask this port, and of what address: the bearer token, the `Host` and the `Origin`.
//!
//! The public port answers whoever can reach its host, so every peer — the clients on this
//! machine included (R-8) — presents the token in `Authorization: Bearer <token>`, and the
//! request's `Host` must name an address of the port: the bound host, a loopback name, the
//! `host:port` form, or an entry of `[settings].gateway_allowed_hosts`; a port bound beyond the
//! loopback (`0.0.0.0`, a LAN address) is also reached by the machine's own interface addresses
//! and its host name (`lan`). A `Host` that names none is 403 `host_forbidden`: the DNS-rebinding rule, stated against the HTTP/1.1-only gate,
//! where the header is the whole of what the client claims to be addressed as. A request that
//! carries an `Origin` (a browser) is held to the same name rule; a request without
//! one is not refused for that, and the port answers no CORS preflight — `OPTIONS` rides the
//! existing method path and no `Access-Control-*` header is ever sent (an engine's own are
//! stripped from its answer by `forward`).
//!
//! The check runs **after the head and before the body is read**: a peer the port will
//! not serve never charges the body budget, takes a queue place, or dials the backend. The
//! compare against the token is constant time over the whole presented value: the length
//! mismatch folds into the same accumulator as the bytes, and no `==` on slices short-circuits.
//! The header counts are part of the rule: exactly one `Host` value and at most one
//! `Origin`, or the request is 403 — a second value is read by no rule here and would reach the
//! backend unchecked, and after a bracketed IPv6 only a port may follow.
//!
//! A port built in token mode **without a token** is the refusal of the keyring, not of the
//! client: the daemon could not read the credential, or the store of a first start
//! failed, and it generated nothing and keeps nothing in memory. Every request of such a port is
//! answered 503 `gateway_token_unavailable` — the fixed words naming the keyring and the remedy,
//! no `Retry-After`, no token text — and the mode the `GET /gateway` read states stays `token`.
//!
//! What the gateway forwards: its **own** bearer value is stripped from `Authorization`
//! (`strip_own_token`) — the backend is not the port's client — and every other value, and any
//! other header the client sent, reaches the backend unchanged. `x-inference-brain-override` is
//! ignored on the public port with the token as without it (BC-22 unchanged: the
//! preflight's only door is `ib switch --override` on the control socket), and `backend_request`
//! strips it as before.
//!
//! The token value lives in memory (this module's `GatewayToken`) and in the OS keyring (named
//! by [`TOKEN_CREDENTIAL`], written and read by `daemon::gateway_token`). It never appears in
//! `Debug`, `Display`, an event, a log line, the `GET /gateway` read, an error body, a plan or
//! an identity.
//!
//! `gateway_auth = off` builds an [`Auth`] with no token; the `Host` and `Origin` rules still
//! hold. It is honoured for a loopback bind, and [`Auth::can_publish`] is the rule that
//! keeps the open port off the world.
//!
//! An `Auth` is built once and shared by `Arc`. The token alone can change under it: a new key
//! the window stored in the keyring is taken up at once through `POST /gateway/token`
//! ([`Auth::replace_token`]), and from that moment the old value is refused. The token
//! sits behind an `RwLock`, a leaf taken for one statement (the compare, the strip, the swap) and
//! never across I/O or an `.await`.

mod lan;

use super::error::GatewayError;
use crate::platform::machine::random_bytes;
use crate::protocol::gateway::GatewayAuthWord;
use crate::sync::RwLockExt;
use crate::telemetry::{EventKind, EventSeverity};
use crate::units::Port;
use hyper::HeaderMap;
use hyper::header::{AUTHORIZATION, HOST, ORIGIN};
use std::fmt;
use std::io;
use std::net::IpAddr;
use std::sync::{Arc, RwLock};

/// The credential name the token is stored under in the OS keyring: the one door `ib gateway
/// token` and the daemon share. A name, not a secret.
pub(crate) const TOKEN_CREDENTIAL: &str = "gateway-token";
/// The bytes of a generated token, as the OS hands them out; the stored text is 64 hex digits.
const TOKEN_BYTES: usize = 32;

/// How the port guards itself, as the daemon was told to build it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AuthMode {
    /// Every peer presents the bearer token, and the `Host`/`Origin` rule stands.
    Token,
    /// No token: loopback binds only ([`Auth::can_publish`]).
    Off,
}

/// The bearer token of the public port, in memory. The value is read for two uses only: the
/// constant-time compare of [`Auth::check`] and the print of `ib gateway token` to the
/// operator's terminal. `Debug` names the fact of a token, never its value.
pub(crate) struct GatewayToken {
    value: String,
}

impl GatewayToken {
    /// A token read from the keyring (or built by a test from a synthetic value).
    pub(crate) fn new(value: String) -> Self {
        Self { value }
    }
    /// A fresh token: `TOKEN_BYTES` from the OS source, in lowercase hex. One draw, one value.
    pub(crate) fn generate() -> Result<Self, io::Error> {
        let bytes = random_bytes(TOKEN_BYTES)?;
        let text = bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        Ok(Self { value: text })
    }
    /// The value, for the two doors that may hold it: the compare, and the operator's terminal.
    pub(crate) fn expose(&self) -> &str {
        &self.value
    }
}

impl fmt::Debug for GatewayToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GatewayToken([redacted])")
    }
}

/// The policy of one gateway: built once by the daemon (or a test), shared by `Arc`, read on
/// every request head and once more on the way out to the backend.
pub(crate) struct Auth {
    mode: AuthMode,
    /// The token of a token-mode port; `None` for `off` and for a port the keyring gave none.
    token: RwLock<Option<GatewayToken>>,
    allowed_hosts: Vec<String>,
}

impl Auth {
    /// The port asks for no token: `gateway_auth = off`. The `Host` and `Origin` rules still
    /// hold (a loopback port is what a DNS-rebinding page aims at), and the bind rule of
    /// [`Self::can_publish`] keeps the port on the loopback.
    #[cfg(test)]
    pub(crate) fn open() -> Arc<Self> {
        Self::open_allowing(Vec::new())
    }

    /// [`Self::open`] with the `[settings].gateway_allowed_hosts` names.
    pub(crate) fn open_allowing(allowed_hosts: Vec<String>) -> Arc<Self> {
        Arc::new(Self {
            mode: AuthMode::Off,
            token: RwLock::new(None),
            allowed_hosts,
        })
    }

    /// The port demands its token. `allowed_hosts` is `[settings].gateway_allowed_hosts`: the
    /// names a `Host` (or `Origin`) may carry beside the bound host and the loopback names.
    pub(crate) fn token(token: GatewayToken, allowed_hosts: Vec<String>) -> Arc<Self> {
        Arc::new(Self {
            mode: AuthMode::Token,
            token: RwLock::new(Some(token)),
            allowed_hosts,
        })
    }

    /// The port demands its token, and **has none**: the keyring could not be read, or refused
    /// the store of a first start. Nothing is generated here and nothing is kept in
    /// memory — a token nobody can read is not a secret, it is a door nobody can open, and a
    /// daemon that drew one on a read error would rotate the value its clients were given. The
    /// mode stays `token`: the `GET /gateway` read says so, the publish rule is the token mode's,
    /// and every request of the port is answered 503 `gateway_token_unavailable` until the
    /// keyring works.
    pub(crate) fn unavailable(allowed_hosts: Vec<String>) -> Arc<Self> {
        Arc::new(Self {
            mode: AuthMode::Token,
            token: RwLock::new(None),
            allowed_hosts,
        })
    }

    /// Whether a presented bearer value (the whole `Authorization` value) is this port's
    /// token: the compare of [`Self::check`], reachable to a test of the token's life.
    #[cfg(test)]
    pub(crate) fn accepts(&self, presented: &str) -> bool {
        self.token
            .read_recover()
            .as_ref()
            .is_some_and(|token| bearer_matches(presented.as_bytes(), token))
    }

    /// The token's text, for the tests of the token's life (generation, restart). Production
    /// never asks the gateway for the value it holds: the daemon built the token and the
    /// operator's terminal reads the keyring.
    #[cfg(all(test, unix))]
    pub(crate) fn token_text(&self) -> Option<String> {
        self.token
            .read_recover()
            .as_ref()
            .map(|token| token.expose().to_owned())
    }

    /// Takes up `token` in place of the one the port holds: the new key the window
    /// stored is the only one accepted from the next request head on, and the old value is
    /// refused. A port in `off` mode asks for no token and keeps none: `false`, nothing changed.
    pub(crate) fn replace_token(&self, token: GatewayToken) -> bool {
        if self.mode != AuthMode::Token {
            return false;
        }
        *self.token.write_recover() = Some(token);
        true
    }

    /// The mode as the `GET /gateway` read states it. The read names the mode; the token
    /// value is not a field of the DTO in any shape. A port that lost its token to the keyring
    /// is still a token-mode port: the read says `token`, and the daemon's event says why.
    pub(crate) fn dto_word(&self) -> GatewayAuthWord {
        match self.mode {
            AuthMode::Token => GatewayAuthWord::Token,
            AuthMode::Off => GatewayAuthWord::Off,
        }
    }

    /// Whether a bind to a loopback (`loopback` naming one) may be published: an open port is
    /// published on the loopback only (LAN exposure is explicit and needs a token).
    pub(crate) fn can_publish(&self, loopback: bool) -> bool {
        self.mode == AuthMode::Token || loopback
    }

    /// The head check: the token, then the `Host`, then the `Origin` of a browser. With
    /// `gateway_auth = off` only the token is not asked for; `Host` and `Origin` are checked in
    /// every mode. A port in token mode that holds no token answers `gateway_token_unavailable`
    /// first: the compare has nothing to compare against, and no request of the port is
    /// served until the keyring works. M-3: exactly one `Host` value and at most one `Origin` —
    /// the rules below read one value, and a second value of either header would be forwarded to
    /// the backend unchecked.
    pub(super) fn check(&self, headers: &HeaderMap, bound_host: &str) -> Result<(), AuthRefusal> {
        if self.mode == AuthMode::Token {
            let presented = self
                .token
                .read_recover()
                .as_ref()
                .map(|token| presents_own_token(token, headers));
            match presented {
                None => return Err(AuthRefusal::TokenUnavailable),
                Some(false) => return Err(AuthRefusal::Token),
                Some(true) => {}
            }
        }
        let mut hosts = headers.get_all(HOST).iter();
        let Some(host) = hosts.next() else {
            return Err(AuthRefusal::Host);
        };
        if hosts.next().is_some() || !self.host_allowed(host.as_bytes(), bound_host) {
            return Err(AuthRefusal::Host);
        }
        let mut origins = headers.get_all(ORIGIN).iter();
        let origin = origins.next();
        if origins.next().is_some() {
            return Err(AuthRefusal::Host);
        }
        if let Some(origin) = origin
            && !self.origin_allowed(origin.as_bytes(), bound_host)
        {
            return Err(AuthRefusal::Host);
        }
        Ok(())
    }

    /// Whether one `Authorization` value of this request is the gateway's own bearer token: the
    /// method of the tests, over the free function the `check` calls.
    #[cfg(test)]
    fn presents_own_token(&self, headers: &HeaderMap) -> bool {
        self.token
            .read_recover()
            .as_ref()
            .is_some_and(|token| presents_own_token(token, headers))
    }
    /// Strip the gateway's own bearer value from `Authorization` before forwarding; every
    /// other value of the client passes unchanged. The header is gone when it held only the
    /// gateway's value: the backend is not this port's client.
    pub(super) fn strip_own_token(&self, headers: &mut HeaderMap) {
        let guard = self.token.read_recover();
        let Some(token) = guard.as_ref() else {
            return;
        };
        let present: Vec<_> = headers.get_all(AUTHORIZATION).iter().collect();
        let kept: Vec<_> = present
            .iter()
            .filter(|value| !bearer_matches(value.as_bytes(), token))
            .map(|value| (*value).clone())
            .collect();
        if kept.len() == present.len() {
            return;
        }
        headers.remove(AUTHORIZATION);
        for value in kept {
            headers.append(AUTHORIZATION, value);
        }
    }

    /// Whether the `Host` header names an address of this port: the bound host, a loopback
    /// name, the `host:port` form, or an entry of `gateway_allowed_hosts` (each read in the
    /// same host form, case-free).
    fn host_allowed(&self, raw: &[u8], bound_host: &str) -> bool {
        let Ok(text) = std::str::from_utf8(raw) else {
            return false;
        };
        self.name_allowed(text, bound_host)
    }

    /// Whether an `Origin` header names an allowed host. `null` (a `file:` URL's origin) names
    /// no host, and so is refused; so is a value whose scheme is not `http`/`https` (a browser
    /// of this build's world reaches the port over HTTP/1.1), and so is one that parses to no
    /// authority.
    fn origin_allowed(&self, raw: &[u8], bound_host: &str) -> bool {
        let Ok(text) = std::str::from_utf8(raw) else {
            return false;
        };
        let Some(rest) = strip_scheme(text) else {
            return false;
        };
        self.name_allowed(authority_of(rest), bound_host)
    }

    /// The name rule, shared by `Host` and `Origin`: cut to the host, and equal — case-free —
    /// to the bound host, a loopback name, or one of the `gateway_allowed_hosts` entries; for a
    /// bind beyond the loopback also an address or the host name of this machine. A name
    /// that is empty matches **nothing**: it is the shape of a value that is not a host
    /// at all — an empty header, a bracketed value with text behind the `]`, a catalog entry of
    /// spaces — and an empty bound host or entry must not make it an address of this port.
    fn name_allowed(&self, text: &str, bound_host: &str) -> bool {
        let name = host_name(text);
        if name.is_empty() {
            return false;
        }
        if is_loopback_name(name) || name.eq_ignore_ascii_case(host_name(bound_host)) {
            return true;
        }
        if self
            .allowed_hosts
            .iter()
            .any(|entry| name.eq_ignore_ascii_case(host_name(entry)))
        {
            return true;
        }
        // A port bound beyond the loopback is reached by the machine's own network names.
        !is_loopback_bind(host_name(bound_host)) && lan::names_this_machine(name)
    }
}

/// `http://host:port/path` → `host:port/path`; no `http(s)` scheme, no answer.
fn strip_scheme(text: &str) -> Option<&str> {
    let (scheme, rest) = text.split_once("://")?;
    scheme
        .eq_ignore_ascii_case("http")
        .then_some(rest)
        .or_else(|| scheme.eq_ignore_ascii_case("https").then_some(rest))
}

/// The authority of an origin's `rest`: up to the first path, query or fragment delimiter,
/// and past any `user@` the header carries.
fn authority_of(rest: &str) -> &str {
    let path = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..path];
    authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
}

/// Whether any `Authorization` value of this request is the gateway's own bearer token: the
/// whole value is compared, and a request that carries the client's own key beside the port's
/// passes on the port's value (`strip_own_token` leaves the client's for the backend).
fn presents_own_token(token: &GatewayToken, headers: &HeaderMap) -> bool {
    headers
        .get_all(AUTHORIZATION)
        .iter()
        .any(|value| bearer_matches(value.as_bytes(), token))
}

/// Which head refusal a request met, and the words of the event it puts in the log. Neither
/// message echoes what the client sent: the answer is the gateway's own, and the value that
/// failed — a token, a name — stays with the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AuthRefusal {
    /// 401 `not_authorised`: no bearer token, or not this port's.
    Token,
    /// 403 `host_forbidden`: a `Host` or an `Origin` that names no address of this port, a
    /// second `Host` value, or more than one `Origin`.
    Host,
    /// 503 `gateway_token_unavailable`: the port is in token mode and holds no token to compare
    /// against, because the keyring could not be read or refused the store.
    TokenUnavailable,
}

impl From<AuthRefusal> for GatewayError {
    fn from(refusal: AuthRefusal) -> Self {
        match refusal {
            AuthRefusal::Token => Self::NotAuthorised,
            AuthRefusal::Host => Self::HostForbidden,
            AuthRefusal::TokenUnavailable => Self::GatewayTokenUnavailable,
        }
    }
}

impl AuthRefusal {
    pub(super) fn event(self) -> EventKind {
        match self {
            Self::Token => EventKind::GatewayAuthRejected,
            Self::Host => EventKind::GatewayHostForbidden,
            // The daemon's start recorded the cause as an Error; every request of the port is the
            // same fact, told at the auth door and throttled apart from a client's wrong key.
            Self::TokenUnavailable => EventKind::GatewayTokenUnavailable,
        }
    }

    pub(super) fn severity(self) -> EventSeverity {
        EventSeverity::Warn
    }

    /// The notice line, in the words a person reads in the app's Recent list: who was turned
    /// away from which port and why. It names no catalog key and no internal rule number, and
    /// the client's value — a token, a name — is never in it; the peer address is the gateway's
    /// own observation.
    pub(super) fn message(self, public: Port, peer: std::net::IpAddr) -> String {
        let rule = match self {
            Self::Token => "An app was turned away: it sent no valid key.",
            Self::Host => {
                "A request was turned away: it named an address this port does not answer to."
            }
            Self::TokenUnavailable => {
                "Every request is turned away: the system key store holds no key for this port. \
                 Unlock the key store and restart the service."
            }
        };
        format!("{rule} (from {peer} to inference port {public})")
    }
}

/// Whether the bound host names this machine: a loopback address, `localhost` or a loopback
/// name. The bind fact as the plan wrote it — `ensure_host` resolves where it may, the
/// `GET /gateway` read never asks DNS. The publish rule of `gateway_auth = off` and
/// the exposure the read states are both this one question.
pub(crate) fn is_loopback_bind(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host.eq_ignore_ascii_case("ip6-localhost")
        || host.eq_ignore_ascii_case("ip6-loopback")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// `value` as `Authorization: Bearer <token>`, compared to `token` in constant time over the
/// whole presented value — a prefix match on the scheme, a folded length-mismatch on the rest.
fn bearer_matches(value: &[u8], token: &GatewayToken) -> bool {
    const BEARER: &[u8] = b"bearer ";
    let scheme_ok =
        value.len() > BEARER.len() && value[..BEARER.len()].eq_ignore_ascii_case(BEARER);
    scheme_ok && constant_time_eq(&value[BEARER.len()..], token.value.as_bytes())
}

/// Equal lengths, equal bytes, no early exit: the length difference folds into the same
/// accumulator the bytes do, so the running time follows the longer of the two values and
/// nothing else.
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let longer = left.len().max(right.len());
    let shorter = left.len().min(right.len());
    // Any length difference is a difference; the accumulator is one byte, and non-zero is all
    // the answer needs.
    let mut diff: u8 = if longer == shorter { 0 } else { 1 };
    for index in 0..longer {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        diff |= a ^ b;
    }
    diff == 0
}

/// The host of a `Host` header value, an `Origin`'s authority, or a catalog entry: the port
/// cut, brackets cut, a bare IPv6 kept whole. M-4: after a closing `]` only nothing, or a `:`
/// and the port's digits, may follow — `[::1]@evil.example` is not a host of this port, and the
/// empty name the rule returns for it is refused by the name rule (an unclosed bracket is the
/// same refusal).
pub(crate) fn host_name(value: &str) -> &str {
    let value = value.trim();
    if let Some(bracketed) = value.strip_prefix('[') {
        let Some((name, rest)) = bracketed.split_once(']') else {
            return "";
        };
        return match rest.strip_prefix(':') {
            None if rest.is_empty() => name,
            Some(port) if !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()) => {
                name
            }
            _ => "",
        };
    }
    match value.rsplit_once(':') {
        Some((head, tail))
            if !head.contains(':')
                && !tail.is_empty()
                && tail.bytes().all(|b| b.is_ascii_digit()) =>
        {
            head
        }
        _ => value,
    }
}

/// The names that stand for this machine. A browser rebinding a name to loopback sends one of
/// the catalog's own names with it; the loopback names pass so the operator's own tools do not
/// have to name the bound address.
fn is_loopback_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1" | "ip6-localhost" | "ip6-loopback"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper::header::HeaderValue;

    const SECRET: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0a1b2c3d4e5f60718293a4b5c6d7e8f90";
    /// The bearer value of these fixtures, as a `&str` a header table can take.
    const BEARER_OF: &str =
        "Bearer 0f1e2d3c4b5a69788796a5b4c3d2e1f0a1b2c3d4e5f60718293a4b5c6d7e8f90";

    fn auth() -> Arc<Auth> {
        Auth::token(
            GatewayToken::new(SECRET.into()),
            vec!["gw.example".to_owned()],
        )
    }
    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(
                hyper::header::HeaderName::from_lowercase(name.to_ascii_lowercase().as_bytes())
                    .unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        map
    }

    #[test]
    fn the_token_compare_covers_the_whole_value_and_its_length() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(!constant_time_eq(b"abc", b"xbc"));
        assert!(!constant_time_eq(b"abc", b"abx"));
        assert!(constant_time_eq(b"", b""));
        assert!(!constant_time_eq(b"", b"a"));
        assert!(!constant_time_eq(&[0u8; 64], &[0u8; 63]));
    }

    #[test]
    fn a_secret_token_prints_nothing_of_its_value() {
        let token = GatewayToken::new(SECRET.into());

        assert_eq!(format!("{token:?}"), "GatewayToken([redacted])");
        assert_eq!(auth().dto_word(), GatewayAuthWord::Token);
    }

    #[test]
    fn the_bearer_value_must_be_this_ports_token_whole() {
        let auth = auth();

        assert!(
            auth.presents_own_token(&headers(&[("authorization", &format!("Bearer {SECRET}"))]))
        );
        assert!(
            auth.presents_own_token(&headers(&[("authorization", &format!("bearer {SECRET}"))]))
        );
        assert!(!auth.presents_own_token(&headers(&[("authorization", "Basic dXNlcjpwYXNz")])));
        assert!(
            !auth.presents_own_token(&headers(&[("authorization", &format!("Bearer {SECRET}0"))]))
        );
        assert!(
            !auth.presents_own_token(&headers(&[("authorization", &format!("Bearer 0{SECRET}"))]))
        );
        assert!(!auth.presents_own_token(&headers(&[("authorization", "Bearer ")])));
        assert!(!auth.presents_own_token(&headers(&[("host", "127.0.0.1")])));
    }

    #[test]
    fn the_host_rule_names_the_bound_host_the_loopback_names_and_the_allowed_hosts() {
        let auth = auth();

        for allowed in [
            "127.0.0.1",
            "127.0.0.1:8081",
            "localhost",
            "localhost:3000",
            "::1",
            "[::1]:8081",
            "gw.example",
            "GW.Example:8443",
        ] {
            assert!(
                auth.host_allowed(allowed.as_bytes(), "127.0.0.1"),
                "{allowed} names an address of the port"
            );
        }
        for forbidden in [
            "evil.example",
            "10.0.0.8",
            "127.0.0.1.evil.example",
            "",
            "gw.examplex",
        ] {
            assert!(
                !auth.host_allowed(forbidden.as_bytes(), "127.0.0.1"),
                "{forbidden:?} names none"
            );
        }
        assert!(auth.host_allowed(b"brain.local:9", "brain.local"));
    }

    /// A port bound to every interface ("Im Heimnetz erreichbar") is reached from the network by
    /// this machine's own names, with the key; a loopback port is not, and a foreign name is
    /// refused on both (the DNS-rebinding rule).
    #[test]
    fn a_port_bound_beyond_the_loopback_answers_to_the_machines_own_names() {
        let auth = auth();
        let with_host = |host: &str| {
            headers(&[
                ("authorization", &format!("Bearer {SECRET}")),
                ("host", host),
            ])
        };
        let mut own = Vec::new();
        if let Some(name) = crate::platform::machine::host_name() {
            own.push(format!("{name}:8081"));
        }
        if let Some(lan) = lan::tests::outbound_address() {
            own.push(match lan {
                IpAddr::V4(ip) => format!("{ip}:8081"),
                IpAddr::V6(ip) => format!("[{ip}]:8081"),
            });
        }
        for host in &own {
            assert_eq!(auth.check(&with_host(host), "0.0.0.0"), Ok(()), "{host}");
            assert_eq!(auth.check(&with_host(host), "::"), Ok(()), "{host}");
            assert_eq!(
                auth.check(&with_host(host), "127.0.0.1"),
                Err(AuthRefusal::Host),
                "{host} on a loopback port"
            );
        }
        for foreign in ["evil.example:8081", "192.0.2.1:8081"] {
            assert_eq!(
                auth.check(&with_host(foreign), "0.0.0.0"),
                Err(AuthRefusal::Host),
                "{foreign}"
            );
        }
        let no_key = headers(&[("host", "127.0.0.1:8081")]);
        assert_eq!(auth.check(&no_key, "0.0.0.0"), Err(AuthRefusal::Token));
    }

    #[test]
    fn the_origin_rule_is_the_host_rule_and_null_is_refused() {
        let auth = auth();

        for allowed in [
            "http://127.0.0.1:8081",
            "http://localhost:3000",
            "https://gw.example",
            "http://user@127.0.0.1:8081",
        ] {
            assert!(
                auth.origin_allowed(allowed.as_bytes(), "127.0.0.1"),
                "{allowed} names an address of the port"
            );
        }
        for forbidden in [
            "null",
            "http://evil.example",
            "ftp://127.0.0.1",
            "not a url",
        ] {
            assert!(
                !auth.origin_allowed(forbidden.as_bytes(), "127.0.0.1"),
                "{forbidden:?} names none"
            );
        }
    }

    #[test]
    fn the_check_demands_the_token_then_the_name_and_an_open_policy_only_the_name() {
        let auth = auth();
        let good = headers(&[
            ("authorization", &format!("Bearer {SECRET}")),
            ("host", "127.0.0.1"),
        ]);

        assert_eq!(auth.check(&good, "127.0.0.1"), Ok(()));
        assert_eq!(
            auth.check(&headers(&[("host", "127.0.0.1")]), "127.0.0.1"),
            Err(AuthRefusal::Token),
            "the token is the first door"
        );
        assert_eq!(
            auth.check(
                &headers(&[("authorization", "Bearer other"), ("host", "127.0.0.1")]),
                "127.0.0.1"
            ),
            Err(AuthRefusal::Token)
        );
        assert_eq!(
            auth.check(
                &headers(&[
                    ("authorization", &format!("Bearer {SECRET}")),
                    ("host", "evil.example")
                ]),
                "127.0.0.1"
            ),
            Err(AuthRefusal::Host),
            "with the token, the name rule stands (DNS rebinding)"
        );
        assert_eq!(
            auth.check(
                &headers(&[
                    ("authorization", &format!("Bearer {SECRET}")),
                    ("host", "127.0.0.1"),
                    ("origin", "http://evil.example"),
                ]),
                "127.0.0.1"
            ),
            Err(AuthRefusal::Host)
        );
        assert_eq!(
            auth.check(&headers(&[]), "127.0.0.1"),
            Err(AuthRefusal::Token),
            "no Host is not the bound host"
        );
        let open = Auth::open();
        assert_eq!(
            open.check(&headers(&[("host", "127.0.0.1")]), "127.0.0.1"),
            Ok(())
        );
        assert_eq!(
            open.check(&headers(&[("host", "evil.example")]), "127.0.0.1"),
            Err(AuthRefusal::Host),
            "without a token, the name rule still stands (DNS rebinding)"
        );
        assert_eq!(
            open.check(
                &headers(&[("host", "127.0.0.1"), ("origin", "http://evil.example")]),
                "127.0.0.1"
            ),
            Err(AuthRefusal::Host)
        );
    }

    /// A port in token mode with no token answers the **same 503** to every request —
    /// with a bearer value, without one, on any name — and the mode stays `token`. Nothing is
    /// compared, because nothing was generated: no presented value can be its token.
    #[test]
    fn a_port_that_lost_its_token_to_the_keyring_answers_no_one() {
        let lost = Auth::unavailable(vec!["gw.example".to_owned()]);

        for (name, value) in [
            ("authorization", BEARER_OF),
            ("host", "127.0.0.1"),
            ("origin", "http://127.0.0.1:8081"),
        ] {
            let headers = headers(&[("host", "127.0.0.1"), (name, value)]);
            assert_eq!(
                lost.check(&headers, "127.0.0.1"),
                Err(AuthRefusal::TokenUnavailable),
                "the `{name}` header of a bearer value the port cannot check: 503"
            );
        }
        assert_eq!(
            lost.check(&headers(&[]), "127.0.0.1"),
            Err(AuthRefusal::TokenUnavailable),
            "an empty request is answered the same way"
        );
        assert_eq!(
            lost.check(&headers(&[("host", "evil.example")]), "127.0.0.1"),
            Err(AuthRefusal::TokenUnavailable),
            "the token door is the first one, so no name is even read"
        );
        assert_eq!(
            lost.dto_word(),
            GatewayAuthWord::Token,
            "the read of `GET /gateway` keeps `token` (R-M3-48)"
        );
        assert!(
            lost.can_publish(false),
            "the port is bound and published as a token-mode port: it is unusable, not open"
        );
        #[cfg(unix)]
        assert!(
            !lost.accepts(&format!("Bearer {SECRET}")),
            "no presented value is the port's token, because the port has none"
        );
        assert_eq!(
            GatewayError::from(AuthRefusal::TokenUnavailable).status(),
            503,
            "the answer is the port's failure, not the client's"
        );
        let words = GatewayError::from(AuthRefusal::TokenUnavailable).to_string();
        for named in ["keyring", "gateway_auth", "off", "loopback"] {
            assert!(words.contains(named), "the words name {named}: {words}");
        }
        assert!(!words.contains(SECRET), "and carry no value: {words}");
        assert!(
            !words.contains("Retry"),
            "the words name no time to wait: {words}"
        );
    }

    /// Exactly one `Host` value and at most one `Origin`. A second value of either is not
    /// read by any rule here, and it reaches the backend unchecked — so the request is refused.
    /// After a bracketed IPv6 only a port may follow.
    #[test]
    fn a_second_host_or_origin_value_and_a_bracket_with_text_behind_it_are_refused() {
        let auth = auth();
        let good = format!("Bearer {SECRET}");

        assert_eq!(
            auth.check(
                &headers(&[
                    ("authorization", good.as_str()),
                    ("host", "127.0.0.1"),
                    ("host", "gw.example"),
                ]),
                "127.0.0.1"
            ),
            Err(AuthRefusal::Host),
            "two Host values: the request names two addresses"
        );
        assert_eq!(
            auth.check(
                &headers(&[
                    ("authorization", good.as_str()),
                    ("host", "127.0.0.1"),
                    ("origin", "http://127.0.0.1:8081"),
                    ("origin", "http://gw.example"),
                ]),
                "127.0.0.1"
            ),
            Err(AuthRefusal::Host),
            "two Origin values: the browser cannot have meant both"
        );
        assert_eq!(
            auth.check(
                &headers(&[
                    ("authorization", good.as_str()),
                    ("host", "127.0.0.1"),
                    ("origin", "http://127.0.0.1:8081"),
                ]),
                "127.0.0.1"
            ),
            Ok(()),
            "one of each is the request a browser sends"
        );
        for smuggled in [
            "[::1]@evil.example",
            "[::1].evil.example",
            "[::1]:8081:443",
            "[::1",
        ] {
            assert!(
                !auth.host_allowed(smuggled.as_bytes(), "127.0.0.1"),
                "{smuggled:?} names no address of this port"
            );
        }
        assert_eq!(host_name("[::1]@evil.example"), "");
        assert_eq!(host_name("[::1]"), "::1");
        assert_eq!(host_name("[::1]:8081"), "::1");
        assert_eq!(host_name("[0:0:0:0:0:0:0:1]:9"), "0:0:0:0:0:0:0:1");
    }

    #[test]
    fn the_gateway_strips_its_own_authorization_value_and_no_other() {
        let auth = auth();

        let mut both = headers(&[
            ("authorization", &format!("Bearer {SECRET}")),
            ("authorization", "Bearer client-key"),
        ]);
        auth.strip_own_token(&mut both);
        let kept: Vec<_> = both
            .get_all(AUTHORIZATION)
            .iter()
            .map(|value| value.to_str().unwrap().to_owned())
            .collect();
        assert_eq!(kept, ["Bearer client-key"]);

        let mut only_own = headers(&[("authorization", &format!("Bearer {SECRET}"))]);
        auth.strip_own_token(&mut only_own);
        assert_eq!(only_own.get_all(AUTHORIZATION).iter().count(), 0);

        let mut foreign = headers(&[("authorization", "Bearer client-key")]);
        auth.strip_own_token(&mut foreign);
        assert_eq!(
            foreign.get_all(AUTHORIZATION).iter().count(),
            1,
            "the client's own value passes untouched"
        );

        Auth::open().strip_own_token(&mut foreign);
        assert_eq!(foreign.get_all(AUTHORIZATION).iter().count(), 1);
    }

    #[test]
    fn an_open_port_is_published_on_loopback_only() {
        assert!(Auth::open().can_publish(true));
        assert!(!Auth::open().can_publish(false));
        assert!(
            auth().can_publish(false),
            "a token publishes the world bind"
        );
        assert_eq!(Auth::open().dto_word(), GatewayAuthWord::Off);
        assert_eq!(auth().dto_word(), GatewayAuthWord::Token);
    }

    #[test]
    fn a_generated_token_is_hex_random_and_its_own_length() {
        let first = GatewayToken::generate().unwrap();
        let second = GatewayToken::generate().unwrap();

        assert_eq!(first.expose().len(), TOKEN_BYTES * 2);
        assert!(first.expose().bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(first.expose(), second.expose());
    }
}
