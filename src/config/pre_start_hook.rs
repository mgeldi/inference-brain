//! The pre-start hook as configuration: a validated loopback target for a best-effort release call.
//! The runner that sends the request lives in `crate::pre_start_hook`.
use crate::units::Port;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Why a `[[settings.pre_start_hooks]]` entry is not valid.
#[derive(Debug, thiserror::Error)]
pub(crate) enum HookError {
    #[error(
        "pre_start_hooks name `{name}` must be non-empty ASCII letters, digits, `-`, `_` or `.`"
    )]
    Name { name: String },
    #[error("pre_start_hooks `{name}` timeout_ms must be between 1 and {MAX_TIMEOUT_MS}")]
    Timeout { name: String },
    #[error("pre_start_hooks `{name}`: {source}")]
    Url {
        name: String,
        #[source]
        source: UrlError,
    },
}

/// Why the `url` of a hook is refused: only plain loopback HTTP is supported.
#[derive(Debug, thiserror::Error)]
pub(crate) enum UrlError {
    #[error("url must not contain whitespace or control characters")]
    Whitespace,
    #[error("url must start with http:// (only plain loopback HTTP is supported)")]
    Scheme,
    #[error("url must not contain credentials")]
    Credentials,
    #[error("host `{host}` is not loopback; only 127.0.0.1, localhost and [::1] are allowed")]
    NotLoopback { host: String },
    #[error("url must not contain a fragment")]
    Fragment,
    #[error("unterminated IPv6 host")]
    UnterminatedHost,
    #[error("invalid port separator")]
    PortSeparator,
    #[error("invalid port `{port}`")]
    Port { port: String },
}

pub(crate) const DEFAULT_TIMEOUT_MS: u64 = 15_000;
/// Hooks run one after the other inside a lifecycle command that has a
/// 120 s deadline; a single hook may not take a large share of it.
pub(crate) const MAX_TIMEOUT_MS: u64 = 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreStartHook {
    pub name: String,
    pub url: String,
    pub timeout_ms: u64,
    /// Model keys that never trigger this hook (the tenant's own models).
    pub skip_models: Vec<String>,
    pub(crate) target: Target,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) host_header: String,
    pub(crate) addresses: Vec<IpAddr>,
    pub(crate) port: Port,
    pub(crate) path: String,
}

impl PreStartHook {
    pub(crate) fn new(
        name: String,
        url: String,
        timeout_ms: Option<u64>,
        skip_models: Vec<String>,
    ) -> Result<Self, HookError> {
        if name.is_empty()
            || !name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        {
            return Err(HookError::Name { name });
        }
        let timeout_ms = timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS);
        if timeout_ms == 0 || timeout_ms > MAX_TIMEOUT_MS {
            return Err(HookError::Timeout { name });
        }
        let target = parse_loopback_url(&url).map_err(|source| HookError::Url {
            name: name.clone(),
            source,
        })?;
        Ok(Self {
            name,
            url,
            timeout_ms,
            skip_models,
            target,
        })
    }

    pub(crate) fn applies_to(&self, model_key: &str) -> bool {
        !self.skip_models.iter().any(|skipped| skipped == model_key)
    }
}

fn parse_loopback_url(url: &str) -> Result<Target, UrlError> {
    if url.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
        return Err(UrlError::Whitespace);
    }
    let rest = url.strip_prefix("http://").ok_or(UrlError::Scheme)?;
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    if authority.contains('@') {
        return Err(UrlError::Credentials);
    }
    let (host, port) = split_host_port(authority)?;
    let addresses = match host.to_ascii_lowercase().as_str() {
        "127.0.0.1" => vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
        "localhost" => vec![
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
        ],
        "[::1]" => vec![IpAddr::V6(Ipv6Addr::LOCALHOST)],
        _ => {
            return Err(UrlError::NotLoopback {
                host: host.to_owned(),
            });
        }
    };
    let path = match path {
        "" => "/".to_string(),
        path if path.starts_with('/') => path.to_string(),
        path => format!("/{path}"),
    };
    if path.contains('#') {
        return Err(UrlError::Fragment);
    }
    Ok(Target {
        host_header: authority.to_string(),
        addresses,
        port,
        path,
    })
}

fn split_host_port(authority: &str) -> Result<(&str, Port), UrlError> {
    let (host, port) = if authority.starts_with('[') {
        let end = authority.find(']').ok_or(UrlError::UnterminatedHost)?;
        let host = &authority[..=end];
        match &authority[end + 1..] {
            "" => (host, None),
            tail => (
                host,
                Some(tail.strip_prefix(':').ok_or(UrlError::PortSeparator)?),
            ),
        }
    } else {
        match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    let port = match port {
        None => Port::from(80),
        Some(port) => port
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .map(Port::from)
            .ok_or_else(|| UrlError::Port {
                port: port.to_owned(),
            })?,
    };
    Ok((host, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_loopback_and_unsafe_urls_are_rejected() {
        for url in [
            "http://example.com/release",
            "http://192.168.1.10:8765/release",
            "http://0.0.0.0:8765/release",
            "http://127.0.0.1.evil.test/release",
            "http://localhost.evil.test/release",
            "http://127.0.0.2:8765/release",
            "http://user:pw@127.0.0.1:8765/release",
            "http://127.0.0.1@evil.test/release",
            "https://127.0.0.1:8765/release",
            "ftp://127.0.0.1/release",
            "127.0.0.1:8765/release",
            "http://127.0.0.1:0/release",
            "http://127.0.0.1:99999/release",
            "http://127.0.0.1:abc/release",
            "http://[::2]:8765/release",
            "http://127.0.0.1:8765/rel ease",
            "http://127.0.0.1:8765/release#frag",
            "",
        ] {
            let error = PreStartHook::new("tenant".into(), url.into(), None, Vec::new())
                .expect_err(&format!("{url} must be rejected"));
            assert!(error.to_string().contains("tenant"), "{url}: {error}");
        }
    }

    #[test]
    fn loopback_urls_parse_with_defaults() {
        for (url, port, path, addresses) in [
            (
                "http://127.0.0.1:8765/api/gpu/release",
                8765,
                "/api/gpu/release",
                1,
            ),
            ("http://127.0.0.1", 80, "/", 1),
            ("http://localhost:9/x?y=1", 9, "/x?y=1", 2),
            ("http://LOCALHOST:9/", 9, "/", 2),
            ("http://[::1]:8765/a", 8765, "/a", 1),
            ("http://127.0.0.1:8765?q=1", 8765, "/?q=1", 1),
        ] {
            let hook = PreStartHook::new("tenant".into(), url.into(), None, Vec::new())
                .unwrap_or_else(|error| panic!("{url}: {error}"));
            assert_eq!(hook.target.port, Port::from(port), "{url}");
            assert_eq!(hook.target.path, path, "{url}");
            assert_eq!(hook.target.addresses.len(), addresses, "{url}");
            assert_eq!(hook.timeout_ms, DEFAULT_TIMEOUT_MS);
        }
    }

    #[test]
    fn names_and_timeouts_are_validated() {
        let url = "http://127.0.0.1:8765/release";
        for name in ["", "has space", "slash/name", "umlaut\u{e4}"] {
            assert!(PreStartHook::new(name.into(), url.into(), None, Vec::new()).is_err());
        }
        for timeout in [0, MAX_TIMEOUT_MS + 1] {
            let error =
                PreStartHook::new("a".into(), url.into(), Some(timeout), Vec::new()).unwrap_err();
            assert!(error.to_string().contains("timeout_ms"), "{error}");
        }
        assert!(
            PreStartHook::new("a".into(), url.into(), Some(MAX_TIMEOUT_MS), Vec::new()).is_ok()
        );
    }

    #[test]
    fn error_text_is_unchanged() {
        let hook = |name: &str, url: &str, timeout: Option<u64>| {
            PreStartHook::new(name.into(), url.into(), timeout, Vec::new())
                .unwrap_err()
                .to_string()
        };
        let ok = "http://127.0.0.1:8765/release";
        assert_eq!(
            hook("bad name", ok, None),
            "pre_start_hooks name `bad name` must be non-empty ASCII letters, digits, `-`, `_` or `.`"
        );
        assert_eq!(
            hook("a", ok, Some(0)),
            "pre_start_hooks `a` timeout_ms must be between 1 and 60000"
        );
        for (url, text) in [
            (
                "http://127.0.0.1:8765/a b",
                "url must not contain whitespace or control characters",
            ),
            (
                "https://127.0.0.1/",
                "url must start with http:// (only plain loopback HTTP is supported)",
            ),
            ("http://user@127.0.0.1/", "url must not contain credentials"),
            (
                "http://example.com/",
                "host `example.com` is not loopback; only 127.0.0.1, localhost and [::1] are allowed",
            ),
            ("http://127.0.0.1/#frag", "url must not contain a fragment"),
            ("http://[::1/", "unterminated IPv6 host"),
            ("http://[::1]x/", "invalid port separator"),
            ("http://127.0.0.1:0/", "invalid port `0`"),
        ] {
            assert_eq!(hook("a", url, None), format!("pre_start_hooks `a`: {text}"));
        }
    }
}
