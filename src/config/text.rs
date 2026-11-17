//! A catalog as text, for the writers that must leave every byte they do not change as it was.
//! `model_rows` finds the `[[models]]` rows of a parsed text (an array of tables or an inline
//! array); `survives_a_render` says whether rendering the whole document back would reproduce the
//! file exactly, which a writer that has to insert keys checks before it touches anything.
//!
//! A render drops a leading byte order mark and writes `\n` for every line ending outside a
//! multi-line string, so the framing is put back from the file's own: the mark, all CRLF if the
//! file has any CRLF (else LF), and a last line the file left open stays open. A file this does
//! not reproduce (mixed endings, a LF-only string in a CRLF file) is not rendered at all.
//! Replacing one value by its position needs none of it.

use toml_edit::{DocumentMut, Item, TableLike, TomlError, Value};

/// The `[[models]]` rows of a parsed catalog, in file order, read from the document's root table.
pub(crate) fn model_rows(root: &dyn TableLike) -> Vec<&dyn TableLike> {
    match root.get("models") {
        Some(Item::ArrayOfTables(rows)) => rows.iter().map(|row| row as &dyn TableLike).collect(),
        Some(Item::Value(Value::Array(rows))) => rows
            .iter()
            .filter_map(Value::as_inline_table)
            .map(|row| row as &dyn TableLike)
            .collect(),
        _ => Vec::new(),
    }
}

/// How many render checks were made of each catalog text, by the first line of the text
/// (`testkit::first_line`): this function, which parses the text, and the check of a text that is
/// parsed already (`profile_edit::PreparedText`). For the tests that pin "once" for a list of edits.
#[cfg(test)]
static RENDER_CHECKS: crate::testkit::Tally = crate::testkit::Tally::new();

/// Notes one render check of `text` (test builds).
#[cfg(test)]
pub(crate) fn note_render_check(text: &str) {
    RENDER_CHECKS.note(crate::testkit::first_line(text));
}

/// How many render checks were made of the text named `name` (test builds).
#[cfg(test)]
pub(crate) fn render_checks_of(name: &str) -> usize {
    RENDER_CHECKS.count(name)
}

/// Whether the document of `text`, rendered and given back its byte order mark and line endings,
/// is `text` byte for byte. `Err` for a text that is not TOML.
pub(crate) fn survives_a_render(text: &str) -> Result<bool, TomlError> {
    #[cfg(test)]
    note_render_check(text);
    let rendered = text.parse::<DocumentMut>()?.to_string();
    Ok(restore_framing(text, &rendered) == text)
}

/// `rendered` with the byte order mark and the line endings of `original` put back.
pub(crate) fn restore_framing(original: &str, rendered: &str) -> String {
    let mark = if original.starts_with('\u{feff}') {
        "\u{feff}"
    } else {
        ""
    };
    let mut unix = rendered.replace("\r\n", "\n");
    // A render ends the last line even when the file did not.
    if !original.ends_with('\n') && unix.ends_with('\n') {
        unix.pop();
    }
    if original.contains("\r\n") {
        format!("{mark}{}", unix.replace('\n', "\r\n"))
    } else {
        format!("{mark}{unix}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_render_is_exact_for_uniform_files_and_refused_for_the_rest() {
        let lf = "# c\n[[models]]\nkey = 'a'\nnote = \"\"\"\nl1\nl2\"\"\"\n";
        let crlf = lf.replace('\n', "\r\n");
        for (text, survives) in [
            (lf.to_owned(), true),
            (lf.trim_end().to_owned(), true),
            (crlf.trim_end().to_owned(), true),
            (crlf.clone(), true),
            (format!("\u{feff}{lf}"), true),
            (format!("\u{feff}{crlf}"), true),
            (String::new(), true),
            // Mixed endings, and a LF-only string in a CRLF file, cannot be put back.
            (lf.replacen("key = 'a'\n", "key = 'a'\r\n", 1), false),
            (crlf.replace("l1\r\nl2", "l1\nl2"), false),
        ] {
            assert_eq!(survives_a_render(&text).unwrap(), survives, "{text:?}");
        }
    }

    #[test]
    fn the_naive_replace_would_have_broken_a_multi_line_string() {
        // The reason for `restore_framing`: a render keeps a raw CRLF inside a multi-line string.
        let crlf = "[[models]]\r\nnote = \"\"\"\r\nl1\r\nl2\"\"\"\r\n";
        let rendered = crlf.parse::<DocumentMut>().unwrap().to_string();
        assert!(rendered.contains("l1\r\nl2"));
        assert!(rendered.replace('\n', "\r\n").contains("\r\r\n"));
        assert_eq!(restore_framing(crlf, &rendered), crlf);
    }

    #[test]
    fn model_rows_reads_both_shapes() {
        for text in [
            "[[models]]\nkey = 'a'\n[[models]]\nkey = 'b'\n",
            "models = [ { key = 'a' }, { key = 'b' } ]\n",
        ] {
            let document = text.parse::<DocumentMut>().unwrap();
            let keys: Vec<_> = model_rows(&*document)
                .iter()
                .filter_map(|row| row.get("key").and_then(Item::as_str).map(str::to_owned))
                .collect();
            assert_eq!(keys, ["a", "b"], "{text}");
        }
    }
}
