//! The scrubber of the diagnostic package (T-05D): what makes a text, a JSON document or a path
//! safe to put in a file a person hands to someone else — on a best-effort basis, never a
//! guarantee. Start at [`scrub_text`] and [`scrub_json`].
//!
//! A line goes through four passes in a fixed order: `@credential:` references, URLs (the userinfo
//! and the secret parameters of the query and the fragment), credential headers (everything after
//! `Authorization`/`Cookie`), and the word pass (a secret-named key hides its value, a flag hides
//! the word after it, a secret shape is removed under any name). A line that is JSON is parsed and
//! scrubbed by its structure instead, field by field. `Home` replaces the user's home by `~`.
//!
//! What the scrubber does not do, and the docs say: it removes shapes and names it knows, not every
//! word a person wrote, so a secret in prose under no key of the list and in no shape is kept; the
//! home of another user and a user name outside a home are not generalised; and a line that
//! contains a fullwidth, zero-width or dash-variant character is folded to plain ASCII for the
//! match, which changes those characters in the output too. A line that holds a JSON-escaped slash
//! (`https:\/\/host\/path`) is unescaped, so a URL or a path written that way is found.
mod headers;
mod home;
mod json;
mod names;
mod shapes;
mod tokens;
mod urls;

pub(crate) use home::Home;
pub(crate) use json::{scrub_json, scrub_json_values};

use serde_json::Value;
use std::borrow::Cow;

/// What a removed value is replaced with: one word, so a person sees the shape of what went.
pub(crate) const REMOVED: &str = "[removed]";
/// The name a `@credential:` reference is written with, in a catalog's environment entry.
const CREDENTIAL_MARKER: &str = "@credential:";

/// `text` with every secret removed and the home collapsed. A line that is a JSON document is
/// scrubbed by its structure and written back compact; a text that is one JSON document as a whole
/// is scrubbed the same way; everything else is scrubbed line by line, the spaces kept as written.
pub(crate) fn scrub_text(text: &str, home: &Home) -> String {
    if let Some(document) = whole_document(text) {
        return render_document(&scrub_json(&document, home), text);
    }
    let scrubbed = text
        .lines()
        .map(|line| scrub_text_line(line, home))
        .collect::<Vec<_>>()
        .join("\n");
    if text.ends_with('\n') {
        format!("{scrubbed}\n")
    } else {
        scrubbed
    }
}

/// A text that parses as a whole as one JSON object or array.
fn whole_document(text: &str) -> Option<Value> {
    let trimmed = text.trim();
    if !trimmed.starts_with(['{', '[']) {
        return None;
    }
    serde_json::from_str::<Value>(trimmed)
        .ok()
        .filter(|value| value.is_object() || value.is_array())
}

/// A document written back the way `original` wrote it: pretty if it spanned several lines.
fn render_document(document: &Value, original: &str) -> String {
    let multiline = original.trim().contains('\n');
    let rendered = if multiline {
        serde_json::to_string_pretty(document)
    } else {
        serde_json::to_string(document)
    }
    .unwrap_or_default();
    if original.ends_with('\n') {
        format!("{rendered}\n")
    } else {
        rendered
    }
}

fn scrub_text_line(line: &str, home: &Home) -> String {
    if let Some(document) = whole_document(line) {
        return scrub_json(&document, home).to_string();
    }
    home.collapse(&scrub_line(line))
}

/// One line of free text with its secrets removed (the home is not collapsed here).
pub(crate) fn scrub_line(line: &str) -> String {
    let folded: Cow<str> = if names::needs_fold(line) {
        Cow::Owned(names::fold(line))
    } else {
        Cow::Borrowed(line)
    };
    let slashes: Cow<str> = if folded.contains("\\/") {
        Cow::Owned(folded.replace("\\/", "/"))
    } else {
        folded
    };
    let marked = scrub_credential_markers(&slashes);
    let urls = urls::scrub_urls(&marked);
    let headers = headers::scrub_headers(&urls);
    tokens::scrub_words(&headers)
}

/// `@credential:name` names an item of the keyring; the reference and its name both go.
fn scrub_credential_markers(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find(CREDENTIAL_MARKER) {
        out.push_str(&rest[..at]);
        out.push_str(REMOVED);
        let after = &rest[at + CREDENTIAL_MARKER.len()..];
        let name = after
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .unwrap_or(after.len());
        rest = &after[name..];
    }
    out.push_str(rest);
    out
}
