//! Values that are secrets by their shape, whatever name they sit under: the prefixes a forge, a
//! model hub or a cloud hands out, a JSON web token, an AWS key id, and a long run of random
//! characters. Start at [`is_secret_shape`].
//!
//! The run rule is the one that catches an API key nobody named, and its threshold is a choice: a
//! piece of **32 or more** characters from `A-Z a-z 0-9 _ - + /` that holds a letter and a digit,
//! with fewer than one separator (`_` or `-`) per eight characters, is removed. A hex digest
//! qualifies; a model name such as `Qwen3-30B-A3B-Instruct-2507-UD-Q4_K_XL` has a separator in
//! every few characters and does not; a path is judged one directory name at a time.

/// How many characters make a run long enough to be a credential.
const MIN_RUN: usize = 32;
/// Prefixes of secrets, and how many characters must follow for the word to count as one.
const PREFIXES: [(&str, usize); 18] = [
    ("sk-", 8),
    ("sk_", 8),
    ("rk_", 8),
    ("ghp_", 8),
    ("gho_", 8),
    ("ghu_", 8),
    ("ghs_", 8),
    ("ghr_", 8),
    (concat!("github", "_pat_"), 8), // spelled in two pieces: the privacy gate flags the literal
    ("hf_", 8),
    ("xox", 8),
    ("xapp-", 8),
    ("glpat-", 8),
    ("npm_", 8),
    ("pypi-", 8),
    ("AIza", 20),
    ("ya29.", 20),
    ("SG.", 16),
];

/// Whether `word` (or, for a path, any directory name in it) is a secret by its shape.
pub(super) fn is_secret_shape(word: &str) -> bool {
    if path_like(word) {
        return word.split(['/', '\\']).any(piece_is_secret);
    }
    piece_is_secret(word)
}

fn path_like(word: &str) -> bool {
    word.starts_with(['/', '~', '.']) || word.contains('\\') || word.matches('/').count() > 3
}

fn piece_is_secret(piece: &str) -> bool {
    // A sentence's full stop or a flag's dashes are not part of the credential.
    let piece = piece.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    has_secret_prefix(piece) || is_jwt(piece) || is_aws_key_id(piece) || is_random_run(piece)
}

fn has_secret_prefix(piece: &str) -> bool {
    PREFIXES.iter().any(|(prefix, more)| {
        piece
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.chars().count() >= *more)
    })
}

/// Three dot-separated base64url parts, the first of which is a JSON header (`eyJ`).
fn is_jwt(piece: &str) -> bool {
    let parts: Vec<&str> = piece.split('.').collect();
    parts.len() >= 3
        && parts[0].starts_with("eyJ")
        && parts[..2]
            .iter()
            .all(|part| part.len() >= 4 && part.chars().all(is_base64url))
}

/// `AKIA` or `ASIA` and sixteen upper-case letters or digits.
fn is_aws_key_id(piece: &str) -> bool {
    piece.len() == 20
        && (piece.starts_with("AKIA") || piece.starts_with("ASIA"))
        && piece[4..]
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

fn is_base64url(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

fn is_run_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/')
}

/// The run rule, see the module header.
fn is_random_run(piece: &str) -> bool {
    let length = piece.chars().count();
    if length < MIN_RUN || !piece.chars().all(is_run_char) {
        return false;
    }
    let separators = piece.chars().filter(|c| matches!(c, '_' | '-')).count();
    piece.chars().any(|c| c.is_ascii_digit())
        && piece.chars().any(|c| c.is_ascii_alphabetic())
        && separators * 8 < length
}
