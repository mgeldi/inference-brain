//! The word pass over one line of text: a line is cut into words, spaces and the punctuation that
//! separates a name from its value, and a value is removed when it follows a name that says it is
//! a secret (`HF_TOKEN=…`, `"api_key": "…"`, `--auth …`, `--api-key=…`) or when it is a secret by
//! its shape, under any name. Start at [`scrub_words`].
//!
//! Every character that can separate a key from its value — any Unicode whitespace, `=`, `:`, `,`,
//! quotes, brackets, the backslash of a JSON-escaped quote — is a token of its own, so
//! `{"timestamp_ms":1,"text":"HF_TOKEN=x"}` has the key `HF_TOKEN` where a split on spaces saw one
//! word. The spaces are kept as they were, so the line keeps its shape.
//!
//! The **value** of a pair is more than the first token after the name. A quoted value is the
//! quoted text. An unquoted value runs to the next space, or to the quote or the closing bracket
//! that encloses the pair, and brackets inside it are part of it: a password is not cut at the
//! first `#`, `:`, `;`, `&`, `,` or `(` it holds (`DB_PASSWORD=a#b` loses `a#b`). A scheme word
//! (`Bearer`, `Basic`) or a wrapper (`Some("…")`) stands before the credential and never instead
//! of it: the scheme stays and the credential after it goes, and a call-like value goes whole.
use super::REMOVED;
use super::names::{
    is_auth_scheme, is_flag, is_key_spelled, is_mode_label, is_name_word, is_secret_name,
};
use super::shapes::is_secret_shape;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Space,
    Word,
    Quote,
    Equals,
    Colon,
    Comma,
    Open,
    Close,
    Escape,
    Other,
}

#[derive(Debug)]
struct Token {
    kind: Kind,
    text: String,
}

fn kind_of(c: char) -> Kind {
    match c {
        c if c.is_whitespace() => Kind::Space,
        '"' | '\'' | '`' => Kind::Quote,
        '=' => Kind::Equals,
        ':' => Kind::Colon,
        ',' => Kind::Comma,
        '(' | '[' | '{' => Kind::Open,
        ')' | ']' | '}' => Kind::Close,
        '\\' => Kind::Escape,
        '&' | '?' | '#' | ';' | '<' | '>' | '|' => Kind::Other,
        _ => Kind::Word,
    }
}

fn lex(line: &str) -> Vec<Token> {
    let mut tokens: Vec<Token> = Vec::new();
    for c in line.chars() {
        let kind = kind_of(c);
        let joins = matches!(kind, Kind::Space | Kind::Word | Kind::Escape);
        match tokens.last_mut() {
            Some(last) if joins && last.kind == kind => last.text.push(c),
            _ => tokens.push(Token {
                kind,
                text: c.to_string(),
            }),
        }
    }
    tokens
}

/// `line` with the value of every secret-named pair and every secret-shaped word removed.
pub(super) fn scrub_words(line: &str) -> String {
    let mut tokens = lex(line);
    let mut at = 0;
    while at < tokens.len() {
        at = if tokens[at].kind == Kind::Word {
            scrub_word(&mut tokens, at)
        } else {
            at + 1
        };
    }
    tokens.iter().map(|token| token.text.as_str()).collect()
}

/// The word at `at`: a secret by shape (it goes, whatever it would otherwise be taken for), the
/// key of a secret pair (its value goes), or neither. Returns where the scan goes on.
fn scrub_word(tokens: &mut [Token], at: usize) -> usize {
    if is_secret_shape(&tokens[at].text) {
        tokens[at].text = REMOVED.into();
        return at + 1;
    }
    if let Some(span) = value_span(tokens, at) {
        let end = span.end;
        blank(tokens, span);
        return end;
    }
    if tokens[at].text.eq_ignore_ascii_case("bearer")
        && let Some(span) = value_after(tokens, skip_noise(tokens, at + 1))
    {
        // `Bearer <credential>` needs no header name before it to be a credential.
        let end = span.end;
        blank(tokens, span);
        return end;
    }
    at + 1
}

/// The tokens of the value that the name at `at` introduces, if it is a secret name with a value.
fn value_span(tokens: &[Token], at: usize) -> Option<Range<usize>> {
    let name = tokens[at].text.as_str();
    if !is_name_word(name) || !is_secret_name(name) {
        return None;
    }
    let after = skip_noise(tokens, after_name(tokens, at));
    let (start, explicit) = separator(tokens, after, name);
    if !(explicit || is_flag(name) || is_key_spelled(name)) {
        return None;
    }
    let span = value_after(tokens, start)?;
    let word = lone_word(&tokens[span.clone()]);
    let mode_word = word.is_some_and(|word| is_mode_label(name, word));
    let another_flag = word.is_some_and(|word| is_flag(word) && is_name_word(word));
    if mode_word || another_flag {
        return None;
    }
    Some(past_scheme(tokens, span))
}

/// The word that is all of `value` but for the punctuation after it (`token,` is the word `token`).
fn lone_word(value: &[Token]) -> Option<&str> {
    let (first, rest) = value.split_first()?;
    let punctuation = rest
        .iter()
        .all(|token| matches!(token.kind, Kind::Comma | Kind::Other | Kind::Close));
    (first.kind == Kind::Word && punctuation).then_some(first.text.as_str())
}

/// `span`, or — when it is an authentication scheme (`Bearer`, `Basic`) — the value after it: the
/// scheme says what kind of credential was sent and stays, the credential behind it is the secret.
fn past_scheme(tokens: &[Token], span: Range<usize>) -> Range<usize> {
    let scheme = lone_word(&tokens[span.clone()]).is_some_and(is_auth_scheme);
    if !scheme {
        return span;
    }
    value_after(tokens, skip_noise(tokens, span.end)).unwrap_or(span)
}

/// The index after the name, and after the quote that closes it when it was written as `"name"`
/// (or `\"name\"`, inside a JSON string that is not JSON).
fn after_name(tokens: &[Token], at: usize) -> usize {
    let opener = tokens[..at]
        .iter()
        .rev()
        .find(|token| token.kind != Kind::Escape)
        .filter(|token| token.kind == Kind::Quote);
    let Some(opener) = opener else {
        return at + 1;
    };
    let next = skip_escapes(tokens, at + 1);
    match tokens.get(next) {
        Some(closer) if closer.kind == Kind::Quote && closer.text == opener.text => next + 1,
        _ => at + 1,
    }
}

fn skip_escapes(tokens: &[Token], from: usize) -> usize {
    let skipped = tokens[from.min(tokens.len())..]
        .iter()
        .take_while(|token| token.kind == Kind::Escape)
        .count();
    from + skipped
}

fn skip_noise(tokens: &[Token], from: usize) -> usize {
    let skipped = tokens[from.min(tokens.len())..]
        .iter()
        .take_while(|token| matches!(token.kind, Kind::Space | Kind::Escape))
        .count();
    from + skipped
}

/// Where the value starts, and whether a `=`, a `:` (or the comma of an argument list after a
/// flag) said it was one.
fn separator(tokens: &[Token], at: usize, name: &str) -> (usize, bool) {
    match tokens.get(at).map(|token| token.kind) {
        Some(Kind::Equals | Kind::Colon) => (skip_noise(tokens, at + 1), true),
        Some(Kind::Comma) if is_flag(name) => (skip_noise(tokens, at + 1), true),
        _ => (at, false),
    }
}

/// The tokens that are the value starting at `start`: a quoted string's content, an unquoted run,
/// or a bracketed list.
fn value_after(tokens: &[Token], start: usize) -> Option<Range<usize>> {
    match tokens.get(start)?.kind {
        Kind::Quote => quoted_content(tokens, start),
        Kind::Word => Some(start..unquoted_end(tokens, start)),
        Kind::Open => Some(start..matching_close(tokens, start) + 1),
        _ => None,
    }
}

/// Where the unquoted value that begins at `start` ends: before the next space, before the quote
/// that closes the string the pair sits in, or before the closing bracket of the group the pair
/// sits in. A bracket group that opens inside the value belongs to it, whole.
fn unquoted_end(tokens: &[Token], start: usize) -> usize {
    let mut at = start;
    while let Some(token) = tokens.get(at) {
        match token.kind {
            Kind::Space | Kind::Quote | Kind::Close => break,
            Kind::Escape
                if tokens
                    .get(at + 1)
                    .is_some_and(|next| next.kind == Kind::Quote) =>
            {
                break;
            }
            Kind::Open => at = matching_close(tokens, at),
            _ => {}
        }
        at += 1;
    }
    at.min(tokens.len())
}

/// The tokens between the quote at `open` and the next quote like it (or the end of the line), less
/// the backslashes that escape the closing quote; `None` for an empty string.
fn quoted_content(tokens: &[Token], open: usize) -> Option<Range<usize>> {
    let quote = tokens[open].text.as_str();
    let close = tokens[open + 1..]
        .iter()
        .position(|token| token.kind == Kind::Quote && token.text == quote)
        .map_or(tokens.len(), |at| open + 1 + at);
    let mut end = close;
    while end > open + 1 && tokens[end - 1].kind == Kind::Escape {
        end -= 1;
    }
    let content = &tokens[open + 1..end];
    let empty = content.iter().all(|token| token.kind == Kind::Space);
    (!empty).then_some(open + 1..end)
}

fn matching_close(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match token.kind {
            Kind::Open => depth += 1,
            Kind::Close => {
                depth -= 1;
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    tokens.len() - 1
}

/// The tokens of `span` become one [`REMOVED`].
fn blank(tokens: &mut [Token], span: Range<usize>) {
    for token in &mut tokens[span.clone()] {
        token.text.clear();
    }
    tokens[span.start].text = REMOVED.into();
}
