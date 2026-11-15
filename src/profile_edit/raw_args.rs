//! The catalog text with one row's raw `args` replaced: what the Expert view of a model page
//! previews while the person is still typing them. Like the rest of `profile_edit` it writes no
//! file; the text is only what the preview loads as a candidate and judges, and every other byte
//! of the file stays as it is (the comments, the order of the keys, the line endings).
//!
//! It is the one step the lift cannot make: a lift only takes tokens **out** of `args`, and the
//! arguments being typed may add any. The preview therefore replaces the row's `args` first, and
//! lifts the typed knob edits out of the arguments that were typed, the way a save of both would.

use toml_edit::{Array, DocumentMut, Item, Value};

use super::{RewriteError, remove_item, row_mut, stays};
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

/// [`with_args`] for a list that differs from the row's by tokens that left it and tokens that joined
/// it at the end, which is every edit of the images switch: the tokens that leave are taken out
/// the way a lift takes them (their comma and their line go, every comment stays where it was) and
/// the ones that join are appended. Anything else, or a list the row does not have yet, is
/// [`with_args`]'s whole refill, and so is a result that does not read back as `args`.
pub(crate) fn with_args_kept(
    original: &str,
    model: &str,
    args: &[String],
) -> Result<String, RewriteError> {
    if !survives_a_render(original)? {
        return Err(RewriteError::Unreproducible);
    }
    let mut document = original.parse::<DocumentMut>()?;
    let row = row_mut(&mut document, model)?;
    let Some(array) = row.get_mut("args").and_then(Item::as_array_mut) else {
        return with_args(original, model, args);
    };
    let old: Vec<String> = array
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let kept = stays(&old.iter().map(String::as_str).collect::<Vec<_>>(), args);
    let mut at = 0;
    for stay in &kept {
        if *stay {
            at += 1;
        } else {
            remove_item(array, at);
        }
    }
    for token in args.iter().skip(kept.iter().filter(|stay| **stay).count()) {
        array.push(token.as_str());
    }
    let text = restore_framing(original, &document.to_string());
    match args_of(&text, model) {
        Some(list) if list == args => Ok(text),
        _ => with_args(original, model, args),
    }
}

/// The string `args` of the row `model` in `text`, when it parses and has them.
fn args_of(text: &str, model: &str) -> Option<Vec<String>> {
    let mut document = text.parse::<DocumentMut>().ok()?;
    let row = row_mut(&mut document, model).ok()?;
    let list = row.get("args")?.as_array()?;
    Some(
        list.iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    )
}
