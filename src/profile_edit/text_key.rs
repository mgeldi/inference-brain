//! The catalog text with one text key of one row set or taken out: what the images switch writes for
//! a row's `mmproj`. Like the rest of `profile_edit` it writes no file, and every other byte of the text
//! stays: the comments, the order of the keys, the spacing and the line endings.
//!
//! A key the row states gets its value replaced where it stands, with the comment that follows it
//! kept. A key the row lacks is inserted, which renders the document, so only a file the render
//! reproduces (`config::text::survives_a_render`) is edited that way, and any other is refused with
//! [`RewriteError::Unreproducible`] and nothing written.

use toml_edit::{DocumentMut, Item, Value};

use super::{RewriteError, row_mut};
use crate::config::text::{restore_framing, survives_a_render};

/// The catalog `original` with the key `key` of the row `model` set to the text `value`. Text that
/// already states it is returned as it is.
pub(crate) fn with_text_key(
    original: &str,
    model: &str,
    key: &str,
    value: &str,
) -> Result<String, RewriteError> {
    if !survives_a_render(original)? {
        return Err(RewriteError::Unreproducible);
    }
    let mut document = original.parse::<DocumentMut>()?;
    let row = row_mut(&mut document, model)?;
    match row.get_mut(key).and_then(Item::as_value_mut) {
        Some(stated) if stated.as_str() == Some(value) => return Ok(original.to_owned()),
        Some(stated) => {
            let decor = stated.decor().clone();
            *stated = Value::from(value);
            *stated.decor_mut() = decor;
        }
        None => {
            row.insert(key, Item::Value(Value::from(value)));
        }
    }
    Ok(restore_framing(original, &document.to_string()))
}

/// The catalog `original` with the key `key` of the row `model` taken out, its line and the comment
/// that ends it with it. Text that does not state the key is returned as it is. Removing renders the
/// document, so a file the render does not reproduce is refused, as for [`with_text_key`].
pub(crate) fn without_text_key(
    original: &str,
    model: &str,
    key: &str,
) -> Result<String, RewriteError> {
    if !survives_a_render(original)? {
        return Err(RewriteError::Unreproducible);
    }
    let mut document = original.parse::<DocumentMut>()?;
    let row = row_mut(&mut document, model)?;
    if row.remove(key).is_none() {
        return Ok(original.to_owned());
    }
    Ok(restore_framing(original, &document.to_string()))
}
