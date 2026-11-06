//! What a name says about the value beside it. A name is folded first (case, width, hidden marks,
//! dash variants), cut into segments at separators and at the humps of a camelCase spelling, and
//! judged segment by segment in both numbers — the singular and the plain plural — so `HF_TOKEN`,
//! `hf-token`, `hfToken`, `HF_TOKENS` and `ＨＦ＿ＴＯＫＥＮ` are one name and `tokenizer`,
//! `max_tokens`, `tokenizers`, `model_key`, `model_keys` and `monkeys` are not secrets. The plural
//! rule is [`stem`]: a segment is judged as written and as its stem, and a word that merely *ends*
//! like a secret word keeps its own shape, because the `key` rule wants the whole segment.
//!
//! The list is a deny-list and is only half of the defence: a value that is a secret by its shape
//! is removed under any name (`shapes`). Where a name is ambiguous the choice is the safe one — a
//! JSON field called `key` is removed — and the exceptions are spelled out below, each with the
//! reason it cannot hold a credential. Start at [`is_secret_name`].

/// Segments that name a secret when they end a segment (`accesstoken`, `client_secret`) or, in the
/// plural, when the stem of the segment does (`api_tokens`, `secrets`).
const STRONG_ENDS: [&str; 13] = [
    "token",
    "secret",
    "password",
    "passwd",
    "passphrase",
    "credential",
    "credentials",
    "apikey",
    "authorization",
    "bearer",
    "cookie",
    "jwt",
    "pwd",
];
/// Segments that name a secret when they begin a segment (`secrets`, `passwords`).
const STRONG_STARTS: [&str; 8] = [
    "secret",
    "passw",
    "credential",
    "authoriz",
    "authentic",
    "bearer",
    "apikey",
    "cookie",
];
/// Compound names, found in the segments written together (`AWS_ACCESS_KEY_ID`).
const COMPOUNDS: [&str; 9] = [
    "accesskey",
    "privatekey",
    "secretkey",
    "signingkey",
    "licensekey",
    "masterkey",
    "encryptionkey",
    "sshkey",
    "sessionkey",
];
/// Short names that are credentials only when a whole segment is exactly that word, in either
/// number (`auth`, `auths`, `sessions`): the same letters inside a longer segment are prose.
const WEAK_SEGMENTS: [&str; 13] = [
    "auth",
    "pass",
    "pw",
    "pat",
    "session",
    "sessionid",
    "jsessionid",
    "sid",
    "private",
    "signature",
    "sig",
    "otp",
    "hft",
];
/// Short flags that carry a credential whatever their long form is called: `curl -u user:pass`
/// and the `--user` family.
const CREDENTIAL_FLAGS: [&str; 4] = ["-u", "--user", "--userpwd", "--proxy-user"];
/// The words before `key` that make it something other than a credential.
const BENIGN_KEY_QUALIFIERS: [&str; 13] = [
    "model",
    "default",
    "cache",
    "sort",
    "primary",
    "foreign",
    "shard",
    "partition",
    "route",
    "group",
    "lookup",
    "row",
    "public",
];
/// The words directly before a `token` segment that make it a count of them, and no credential:
/// `max_tokens`, `prompt_tokens`, `generated_tokens`. Only the segment right before the token is
/// read: a scan of the whole name would let `max_github_token` through.
const TOKEN_QUANTITIES: [&str; 24] = [
    "max",
    "min",
    "total",
    "num",
    "n",
    "prompt",
    "completion",
    "generated",
    "cached",
    "prefill",
    "decode",
    "decoded",
    "evaluated",
    "reasoning",
    "used",
    "vocab",
    "vocabulary",
    "embedding",
    "embeddings",
    "count",
    "counts",
    "budget",
    "length",
    "len",
];
/// Words that name a count only before the PLURAL `tokens` (`input_tokens`, `cache_tokens`), and a
/// credential before the singular: `INPUT_TOKEN` is how a CI runner hands an action its token,
/// `IMAGE_REGISTRY_TOKEN` and `CACHE_SERVER_TOKEN` are credentials too.
const PLURAL_TOKEN_QUANTITIES: [&str; 10] = [
    "input", "output", "image", "vision", "cache", "context", "usage", "limit", "rate", "size",
];
/// The words after a `token` segment that make it a vocabulary entry, an identifier or a measure,
/// and no credential: `token_embd`, `token_id`, `token_count`, `tokens_per_second`. Read in either
/// number, and anywhere after the token.
///
/// `id` and `type` sit here and not in the quantities: `token_id` names an identifier, while
/// `id_token` is one of the three tokens of an OpenID Connect reply and is a credential.
const TOKEN_NOUNS: [&str; 20] = [
    "embd",
    "embedding",
    "embeddings",
    "id",
    "ids",
    "type",
    "types",
    "count",
    "counts",
    "limit",
    "budget",
    "usage",
    "size",
    "length",
    "len",
    "rate",
    "bias",
    "per",
    "second",
    "sec",
];
/// Values that are the closed words of a guard's mode, never a credential: `auth` is `token` or
/// `off`, which is the answer of `GET /gateway` and a catalog key.
const MODE_LABELS: [&str; 2] = ["token", "off"];
/// The authentication schemes that precede a credential.
const SCHEMES: [&str; 11] = [
    "bearer",
    "basic",
    "token",
    "digest",
    "negotiate",
    "ntlm",
    "bot",
    "mac",
    "hmac",
    "apikey",
    "aws4-hmac-sha256",
];

/// `text` with the marks that hide a name removed and the look-alikes of ASCII put back: the zero
/// width and soft-hyphen characters are dropped, the fullwidth forms become their ASCII letters
/// and the dash variants become `-`. Case is kept.
pub(super) fn fold(text: &str) -> String {
    text.chars().filter_map(fold_char).collect()
}

/// Whether [`fold`] would change `text`: a line without such a character is left alone.
pub(super) fn needs_fold(text: &str) -> bool {
    text.chars().any(|c| fold_char(c) != Some(c))
}

fn fold_char(c: char) -> Option<char> {
    match c {
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}' | '\u{202a}'..='\u{202e}' => {
            None
        }
        '\u{2010}'..='\u{2013}' | '\u{2212}' | '\u{fe58}' | '\u{fe63}' | '\u{ff0d}' => Some('-'),
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(u32::from(c) - 0xfee0),
        other => Some(other),
    }
}

/// `name` cut into lowercase segments at every non-alphanumeric character and, when `camel`, at
/// the humps of a camelCase spelling (`apiKey` is `api`, `key`; `APIKey` is `api`, `key`).
fn segments(folded: &str, camel: bool) -> Vec<String> {
    let chars: Vec<char> = folded.chars().collect();
    let mut found: Vec<String> = Vec::new();
    let mut current = String::new();
    for (at, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            flush(&mut found, &mut current);
            continue;
        }
        let hump = camel && at > 0 && starts_hump(chars[at - 1], c, chars.get(at + 1).copied());
        if hump {
            flush(&mut found, &mut current);
        }
        current.extend(c.to_lowercase());
    }
    flush(&mut found, &mut current);
    found
}

/// The two readings of a name: cut at separators only (`ToKeN` is `token`), and cut at humps too
/// (`apiKey` is `api`, `key`). A name is judged by both.
fn segmentations(name: &str) -> [Vec<String>; 2] {
    let folded = fold(name);
    [segments(&folded, false), segments(&folded, true)]
}

fn flush(found: &mut Vec<String>, current: &mut String) {
    if !current.is_empty() {
        found.push(std::mem::take(current));
    }
}

/// Whether `c`, after `before` and ahead of `after`, begins a new camelCase word.
fn starts_hump(before: char, c: char, after: Option<char>) -> bool {
    if !c.is_uppercase() {
        return false;
    }
    let before_a_word = before.is_numeric() || before.is_uppercase();
    before.is_lowercase() || (before_a_word && after.is_some_and(char::is_lowercase))
}

/// Whether `name` names a secret: a credential word in any of its spellings, in any case.
pub(crate) fn is_secret_name(name: &str) -> bool {
    is_credential_flag(name) || segmentations(name).iter().any(|segments| judge(segments))
}

fn is_credential_flag(name: &str) -> bool {
    let folded = fold(name).to_ascii_lowercase();
    CREDENTIAL_FLAGS.contains(&folded.as_str())
}

fn judge(segments: &[String]) -> bool {
    if segments.is_empty() {
        return false;
    }
    let joined = segments.concat();
    segments
        .iter()
        .enumerate()
        .any(|(at, segment)| segment_names_a_secret(segments, at, segment))
        || COMPOUNDS.iter().any(|word| joined.contains(word))
        || names_a_key(segments)
}

/// `segment` with a plain plural `s` removed: `keys` is `key`, `secrets` is `secret`, `monkeys` is
/// `monkey` (and `monkey` is no key, because the `key` rule wants the whole segment). An irregular
/// plural stays as it is written (`passes`, `buses`), and a stem of one letter is no word (`as`).
fn stem(segment: &str) -> &str {
    match segment.strip_suffix('s') {
        Some(root) if root.chars().count() >= 2 => root,
        _ => segment,
    }
}

/// The two forms a segment is judged by: as it is written, and as its singular.
fn forms(segment: &str) -> [&str; 2] {
    [segment, stem(segment)]
}

fn segment_names_a_secret(all: &[String], at: usize, segment: &str) -> bool {
    if forms(segment)
        .iter()
        .any(|word| WEAK_SEGMENTS.contains(word))
    {
        return true;
    }
    let strong = forms(segment).iter().any(|word| {
        STRONG_ENDS.iter().any(|end| word.ends_with(end))
            || STRONG_STARTS.iter().any(|start| word.starts_with(start))
    });
    strong && !is_token_count(all, at, segment)
}

/// `token` in `token_embd`, `token_count`, `max_token`, `prompt_tokens`, `tokens_per_second`: a
/// vocabulary entry or a count of them, in either number. A `token` or `tokens` with nothing beside
/// it names the credential itself.
fn is_token_count(all: &[String], at: usize, segment: &str) -> bool {
    is_token_word(segment) && (quantified_before(all, at) || noun_after(all, at))
}

/// The word `token`, singular or plural: a bare `tokens` field is a list of credentials, not a
/// count.
fn is_token_word(segment: &str) -> bool {
    matches!(segment, "token" | "tokens")
}

/// A quantity word directly before the token at `at`: `max_tokens`, `prompt_tokens`, and the
/// words of [`PLURAL_TOKEN_QUANTITIES`] only before the plural (`input_tokens`, not `input_token`).
fn quantified_before(all: &[String], at: usize) -> bool {
    let Some(before) = at.checked_sub(1).and_then(|index| all.get(index)) else {
        return false;
    };
    let plural = all.get(at).is_some_and(|segment| segment == "tokens");
    count_word(before, &TOKEN_QUANTITIES)
        || (plural && count_word(before, &PLURAL_TOKEN_QUANTITIES))
}

/// A noun directly after the token at `at`: `token_ids`, `tokens_per_second`.
fn noun_after(all: &[String], at: usize) -> bool {
    all.get(at + 1)
        .is_some_and(|word| count_word(word, &TOKEN_NOUNS))
}

/// Whether `word` is one of `words`, written in the plural or the singular.
fn count_word(word: &str, words: &[&str]) -> bool {
    forms(word).iter().any(|form| words.contains(form))
}

/// `key` or `keys` as the last segment: a credential unless a word before it says what it keys
/// (`model_keys`, `public_keys`, `sort_keys`).
fn names_a_key(segments: &[String]) -> bool {
    let Some((last, before)) = segments.split_last() else {
        return false;
    };
    matches!(last.as_str(), "key" | "keys")
        && !before
            .iter()
            .any(|word| BENIGN_KEY_QUALIFIERS.contains(&word.as_str()))
}

/// Whether `value` is one of the closed mode words of a guard under a name that carries `auth`
/// (`auth = "token"` says how the port is guarded and holds no credential).
pub(crate) fn is_mode_label(name: &str, value: &str) -> bool {
    let carries_auth = segmentations(name)
        .iter()
        .any(|segments| segments.iter().any(|segment| segment == "auth"));
    carries_auth && MODE_LABELS.contains(&value)
}

/// An authentication scheme word: what stands before a credential in a header.
pub(super) fn is_auth_scheme(word: &str) -> bool {
    SCHEMES
        .iter()
        .any(|scheme| word.eq_ignore_ascii_case(scheme))
}

/// Whether `word` is written like a name: identifier characters and nothing else, so a path or a
/// sentence fragment is never taken for the key of a pair.
pub(super) fn is_name_word(word: &str) -> bool {
    let folded = fold(word);
    let trimmed = folded.trim_start_matches('-');
    !trimmed.is_empty()
        && folded.chars().count() <= 64
        && trimmed.chars().any(char::is_alphabetic)
        && folded
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// A flag: `--api-key`, `-k`.
pub(super) fn is_flag(word: &str) -> bool {
    fold(word).starts_with('-')
}

/// A word spelled like a key of a config file or an environment variable, which hides the word
/// after it even with no `=` between them.
pub(super) fn is_key_spelled(word: &str) -> bool {
    let folded = fold(word);
    folded.contains(['_', '-', '.'])
        || folded
            .chars()
            .zip(folded.chars().skip(1))
            .any(|(before, after)| before.is_lowercase() && after.is_uppercase())
}

/// An environment variable's name: capitals, digits and at least one underscore (`HF_TOKEN`). Unlike
/// `token-saver`, a tag in a list of tags, it is a name that is followed by its value.
pub(super) fn is_env_name(word: &str) -> bool {
    let folded = fold(word);
    folded.contains('_')
        && folded.chars().any(char::is_alphabetic)
        && !folded
            .chars()
            .any(|c| c.is_lowercase() || !(c.is_alphanumeric() || c == '_'))
}

/// A header-style name that is a credential whatever follows: used by the URL parameters.
pub(super) fn is_secret_parameter(name: &str) -> bool {
    let folded = fold(name).to_ascii_lowercase();
    is_secret_name(name) || matches!(folded.as_str(), "code" | "t" | "k")
}
