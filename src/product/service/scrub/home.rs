//! The home directory of the person who exports, replaced by `~`. A home has more spellings than
//! the one the environment gave: with or without a trailing separator, as the canonical path a
//! link resolves to, with forward slashes, and — in a JSON document — with its backslashes doubled
//! (`C:\\Users\\someone`). A Windows home is matched without regard to case. Start at
//! [`Home::collapse`]. Other users' homes and the user name outside a home are not generalised:
//! the package says so in its manifest and its documentation.
use std::path::PathBuf;

/// One way a home is written in text.
#[derive(Debug)]
struct Spelling {
    text: String,
    /// Backslashes doubled, as a JSON string holds a Windows path.
    escaped: bool,
    ignore_case: bool,
}

/// The spellings of the homes of a run.
#[derive(Debug, Default)]
pub(crate) struct Home {
    spellings: Vec<Spelling>,
}

impl Home {
    /// No home: nothing is collapsed.
    pub(crate) fn none() -> Self {
        Self::default()
    }

    /// Every spelling of each of `paths`, the longest first.
    pub(crate) fn of(paths: &[PathBuf]) -> Self {
        let mut spellings: Vec<Spelling> = paths
            .iter()
            .flat_map(|path| variants(path.to_string_lossy().trim_end_matches(['/', '\\'])))
            .collect();
        spellings.sort_by(|left, right| {
            let by_length = right.text.len().cmp(&left.text.len());
            by_length.then_with(|| left.text.cmp(&right.text))
        });
        spellings.dedup_by(|later, earlier| later.text == earlier.text);
        Self { spellings }
    }

    /// `text` with every complete occurrence of a home replaced by `~`. A match counts when the
    /// path ends there: at the end of the text, before a separator, or before the punctuation a
    /// document writes after a value. A name that merely begins like the home (`/data/modelsx`
    /// under `/data/models`) is left alone.
    pub(crate) fn collapse(&self, text: &str) -> String {
        self.spellings
            .iter()
            .fold(text.to_owned(), |text, spelling| {
                collapse_one(&text, spelling)
            })
    }
}

/// The spellings of one home with its trailing separators removed: as given, with forward slashes,
/// and (when it has backslashes) with them doubled. An empty home has none.
fn variants(text: &str) -> Vec<Spelling> {
    if text.is_empty() {
        return Vec::new();
    }
    let ignore_case = is_windows_path(text);
    let spelling = |text: String, escaped: bool| Spelling {
        text,
        escaped,
        ignore_case,
    };
    let mut found = vec![
        spelling(text.to_owned(), false),
        spelling(text.replace('\\', "/"), false),
    ];
    if text.contains('\\') {
        found.push(spelling(text.replace('\\', "\\\\"), true));
    }
    found
}

fn is_windows_path(text: &str) -> bool {
    let mut chars = text.chars();
    let drive = chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':');
    drive || text.starts_with("\\\\")
}

fn collapse_one(text: &str, spelling: &Spelling) -> String {
    let (haystack, needle) = if spelling.ignore_case {
        (
            text.to_ascii_lowercase(),
            spelling.text.to_ascii_lowercase(),
        )
    } else {
        (text.to_owned(), spelling.text.clone())
    };
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    while let Some(found) = haystack[copied..].find(&needle) {
        let start = copied + found;
        let end = start + needle.len();
        out.push_str(&text[copied..start]);
        let (replacement, consumed) = ending(&text[end..], spelling.escaped);
        match replacement {
            Some(replacement) => out.push_str(replacement),
            None => out.push_str(&text[start..end]),
        }
        copied = end + consumed;
    }
    out.push_str(&text[copied..]);
    out
}

/// What replaces a home that is followed by `after`, and how many bytes of `after` it takes: `~/`
/// for a separator, `~` for the end of the path, and nothing for a longer name.
fn ending(after: &str, escaped: bool) -> (Option<&'static str>, usize) {
    if after.starts_with('/') {
        return (Some("~/"), 1);
    }
    if escaped && after.starts_with("\\\\") {
        return (Some("~/"), 2);
    }
    if !escaped && after.starts_with('\\') {
        return (Some("~/"), 1);
    }
    let continues = after
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '~'));
    (if continues { None } else { Some("~") }, 0)
}
