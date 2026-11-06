//! URLs inside a line of text. A URL carries a credential in two places the word rules never see:
//! the userinfo before the `@` of its authority (`https://user:pass@host/`, `https://token@host/`)
//! and the parameters of its query and fragment (`?token=…`, `?sig=…`, `#access_token=…`). The
//! host and the path stay, because they are what a maintainer reads — except the path of a webhook,
//! whose last segments *are* the credential (`hooks.slack.com/services/T…/B…/…`,
//! `discord.com/api/webhooks/<id>/<token>`). Start at [`scrub_urls`].
use super::REMOVED;
use super::names::is_secret_parameter;
use super::shapes::is_secret_shape;

/// The path segment after which a webhook URL holds nothing but its secret, and the host it is
/// specific to (an empty host is any host).
const WEBHOOKS: [(&str, &str); 3] = [
    ("hooks.slack.com", "/services/"),
    ("", "/webhooks/"),
    ("", "/webhook/"),
];

/// What ends a URL in running text.
fn ends_url(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | '\\' | ')' | '}' | '|')
}

/// `line` with the userinfo of every `scheme://` URL removed, and every query or fragment
/// parameter whose name is a secret or whose value is a secret shape.
pub(super) fn scrub_urls(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let body_start = at + 3;
        let body = &rest[body_start..];
        let length = body.find(ends_url).unwrap_or(body.len());
        out.push_str(&rest[..body_start]);
        out.push_str(&scrub_body(&body[..length]));
        rest = &body[length..];
    }
    out.push_str(rest);
    out
}

/// A URL after its `://`: the authority, then the path, the query and the fragment.
fn scrub_body(body: &str) -> String {
    let authority_end = body.find(['/', '?', '#']).unwrap_or(body.len());
    let (authority, tail) = body.split_at(authority_end);
    let authority = match authority.rfind('@') {
        Some(at) => format!("{REMOVED}{}", &authority[at..]),
        None => authority.to_owned(),
    };
    let tail = scrub_webhook(&authority, tail);
    // A URL inside the path or a parameter (`?next=https://user:pass@host/`) is found too: the
    // authority and the rest are read again as text, which is shorter than the URL by one scheme.
    scrub_urls(&format!("{authority}{}", scrub_tail(&tail)))
}

/// `tail` with the path after a webhook's marker segment replaced: it is the webhook's secret.
fn scrub_webhook(authority: &str, tail: &str) -> String {
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let (path, rest) = tail.split_at(path_end);
    for (webhook_host, marker) in WEBHOOKS {
        let on_host = webhook_host.is_empty() || host.eq_ignore_ascii_case(webhook_host);
        let Some(at) = path.find(marker).filter(|_| on_host) else {
            continue;
        };
        let secret = &path[at + marker.len()..];
        if secret.is_empty() || secret == REMOVED {
            continue;
        }
        return format!("{}{REMOVED}{rest}", &path[..at + marker.len()]);
    }
    tail.to_owned()
}

/// The path, query and fragment: the parameters of the last two are judged one by one.
fn scrub_tail(tail: &str) -> String {
    let Some(start) = tail.find(['?', '#']) else {
        return tail.to_owned();
    };
    let (path, parameters) = tail.split_at(start + 1);
    let mut out = String::from(path);
    for piece in parameters.split_inclusive(['&', ';', '#', '?']) {
        out.push_str(&scrub_parameter(piece));
    }
    out
}

/// One `name=value` piece with the separator that ends it kept.
fn scrub_parameter(piece: &str) -> String {
    let (core, separator) = match piece.char_indices().last() {
        Some((at, '&' | ';' | '#' | '?')) => (&piece[..at], &piece[at..]),
        _ => (piece, ""),
    };
    let Some((name, value)) = core.split_once('=') else {
        return piece.to_owned();
    };
    let secret = is_secret_parameter(name) || is_secret_shape(value);
    if secret && !value.is_empty() && value != REMOVED {
        return format!("{name}={REMOVED}{separator}");
    }
    piece.to_owned()
}
