//! The catalog text with one row's raw `args` replaced: what the Expert view of a model page
//! previews while the person is still typing them. Like the rest of `profile_edit` it writes no
//! file; the text is only what the preview loads as a candidate and judges, and every other byte
//! of the file stays as it is (the comments, the order of the keys, the line endings).
//!
//! It is the one step the lift cannot make: a lift only takes tokens **out** of `args`, and the
//! arguments being typed may add any. The preview therefore replaces the row's `args` first, and
//! lifts the typed knob edits out of the arguments that were typed, the way a save of both would.

use toml_edit::{Array, DocumentMut, Item, Value};

use super::{RewriteError, row_mut};
use crate::config::text::{restore_framing, survives_a_render};

/// The catalog `original` with the `args` of the row `model` set to `args`. The row gets an
/// `args` key when it has none. Text that already states these arguments is returned as it is.
pub(crate) fn with_args(
    original: &str,
    model: &str,
    args: &[String],
) -> Result<String, RewriteError> {
    if !survives_a_render(original)? {
        return Err(RewriteError::Unreproducible);
    }
    let mut document = original.parse::<DocumentMut>()?;
    let row = row_mut(&mut document, model)?;
    let stated: Option<Vec<&str>> = match row.get("args") {
        None => None,
        Some(item) => {
            let array = item.as_array().ok_or_else(|| RewriteError::WrongShape {
                model: model.to_owned(),
                key: "args",
                shape: "a list",
            })?;
            Some(array.iter().filter_map(Value::as_str).collect())
        }
    };
    let same = stated.as_ref().is_some_and(|stated| {
        stated.len() == args.len() && stated.iter().zip(args).all(|(a, b)| a == b)
    });
    if same || (stated.is_none() && args.is_empty()) {
        return Ok(original.to_owned());
    }
    // The list is refilled in place, so the comment that sits beside it stays.
    match row.get_mut("args").and_then(Item::as_array_mut) {
        Some(array) => {
            array.clear();
            array.extend(args.iter().map(String::as_str));
        }
        None => {
            let words: Array = args.iter().map(String::as_str).collect();
            row.insert("args", Item::Value(Value::Array(words)));
        }
    }
    Ok(restore_framing(original, &document.to_string()))
}
