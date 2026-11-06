//! The hub's words, made fit to print: one line, a limited length, nothing that moves the cursor or
//! turns the text round.
//!
//! A licence, an error message and a search tag are written by the author of a repository or by a
//! host this client does not control, and they reach the job's message, the window and a log. A
//! control character can rewrite a terminal's line, and a bidirectional override (U+202E and its
//! relatives) can make a harmless word read as another one; both are dropped here, with the
//! zero-width marks that hide a difference between two words, the line and paragraph separators
//! (U+2028, U+2029), which some readers break a line at, and the Unicode **tag characters**
//! (U+E0000–U+E007F), which are invisible and carry data a person never sees. A name a person is
//! shown goes through this function: what is not visible cannot be part of the name they choose.

/// `text` as one plain line of at most `limit` characters: control, line-separating, invisible and
/// tag characters are dropped, and the ends are trimmed.
pub(super) fn plain_text(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|ch| !ch.is_control() && !is_invisible(*ch))
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// A character that is no control one and still changes how a line reads, hides that two texts
/// differ, or carries data that is invisible. `char::is_control` is the Cc category, which is
/// **not** U+2028 and U+2029, and reaches no plane-14 tag.
fn is_invisible(ch: char) -> bool {
    matches!(
        ch,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{2029}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{FEFF}'
    )
}
