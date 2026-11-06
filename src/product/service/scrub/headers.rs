//! Credential headers inside a line of text. `Authorization` and `Cookie` (which also reach
//! `Proxy-Authorization` and `Set-Cookie`) hold a value that is more than one word —
//! `Bearer <token>`, `a=b; session=<id>` — so everything after the name, up to the end of the line
//! or the closing quote the header sits in, is the value, in whatever quoting, spacing and
//! separator (`:` or `=`) the line wrote it. The scheme word (`Bearer`, `Basic`) stays, because it
//! says what kind of credential was sent. Start at [`scrub_headers`].
use super::REMOVED;
use super::names::is_auth_scheme;
use std::ops::Range;

/// The header names whose values are credentials; matched without regard to case.
const HEADER_NAMES: [&str; 2] = ["authorization", "cookie"];
/// Where the value of one header is, in the line.
struct Hit {
    value: Range<usize>,
}

/// `line` with the value of every credential header removed.
pub(super) fn scrub_headers(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut copied = 0;
    let lower = line.to_ascii_lowercase();
    while let Some(hit) = find_header(line, &lower, copied) {
        out.push_str(&line[copied..hit.value.start]);
        out.push_str(&redact_value(&line[hit.value.clone()]));
        copied = hit.value.end;
    }
    out.push_str(&line[copied..]);
    out
}

/// The first header whose name begins at or after `from`.
fn find_header(line: &str, lower: &str, from: usize) -> Option<Hit> {
    HEADER_NAMES
        .iter()
        .flat_map(|name| {
            lower
                .match_indices(name)
                .map(move |(start, found)| (start, start + found.len()))
        })
        .filter(|(start, _)| *start >= from)
        .filter_map(|(start, end)| hit_at(line, start, end))
        .min_by_key(|hit| hit.value.start)
}

/// The header whose name is `line[start..end]`, when it is one: a name on its own, then `:` or `=`.
fn hit_at(line: &str, start: usize, end: usize) -> Option<Hit> {
    let before = line[..start].chars().next_back();
    if before.is_some_and(char::is_alphanumeric) {
        return None;
    }
    let closed = line[end..].starts_with(['"', '\'']);
    let after_name = if closed { end + 1 } else { end };
    let separator = after_name + whitespace_len(&line[after_name..]);
    if !line[separator..].starts_with([':', '=']) {
        return None;
    }
    let value_start = separator + 1 + whitespace_len(&line[separator + 1..]);
    let enclosing = enclosing_quote(&line[..start]).filter(|_| !closed);
    let value = value_range(line, value_start, enclosing, closed);
    (!line[value.clone()].trim().is_empty()).then_some(Hit { value })
}

fn whitespace_len(text: &str) -> usize {
    text.len() - text.trim_start().len()
}

/// The quote the name was written inside (`"Authorization: ...`), if the text before it ends in one.
fn enclosing_quote(before: &str) -> Option<char> {
    before
        .trim_end_matches('\\')
        .chars()
        .next_back()
        .filter(|c| matches!(c, '"' | '\''))
}

/// The bytes of the value: a quoted string's content, or the rest up to the closing quote of the
/// header's own quotes, or up to the end of a JSON member, or the rest of the line.
fn value_range(
    line: &str,
    start: usize,
    enclosing: Option<char>,
    key_quoted: bool,
) -> Range<usize> {
    let rest = &line[start..];
    let unescaped = rest.trim_start_matches('\\');
    if let Some(quote) = unescaped.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let content = start + (rest.len() - unescaped.len()) + 1;
        return content..quoted_end(line, content, quote);
    }
    let end = match (enclosing, key_quoted) {
        (Some(quote), _) => quoted_end(line, start, quote),
        (None, true) => start + member_end(rest),
        (None, false) => line.len(),
    };
    start..end
}

/// Where an unquoted JSON member value ends: at the first `,`, `}` or `]` that is not inside a
/// bracket pair the value opened (`[removed]` is one value).
fn member_end(value: &str) -> usize {
    let mut depth = 0usize;
    for (at, c) in value.char_indices() {
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' if depth > 0 => depth -= 1,
            ']' | '}' => return at,
            ',' if depth == 0 => return at,
            _ => {}
        }
    }
    value.len()
}

/// Where the string that began before `from` and is closed by `quote` ends: before the quote and
/// the backslash that escapes it, or at the end of the line.
fn quoted_end(line: &str, from: usize, quote: char) -> usize {
    match line[from..].find(quote) {
        Some(at) => from + line[from..from + at].trim_end_matches('\\').len(),
        None => line.len(),
    }
}

/// `value` with its credential replaced, the scheme word and the trailing space kept.
fn redact_value(value: &str) -> String {
    let body = value.trim_end();
    let trailing = &value[body.len()..];
    let (scheme, secret) = split_scheme(body);
    if secret.trim().is_empty() {
        return value.to_owned();
    }
    format!("{scheme}{REMOVED}{trailing}")
}

/// `text` as its scheme word with the space after it, and the rest.
fn split_scheme(text: &str) -> (&str, &str) {
    let Some(word_end) = text.find(char::is_whitespace) else {
        return ("", text);
    };
    if !is_auth_scheme(&text[..word_end]) {
        return ("", text);
    }
    let rest = text[word_end..].trim_start();
    text.split_at(text.len() - rest.len())
}
