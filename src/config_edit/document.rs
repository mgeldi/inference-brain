//! Setting the context of one model inside a catalog text, naming the engine of one row, and
//! touching nothing else. The text is parsed with `toml_edit`, which reports where each value
//! sits, and only that value's bytes are replaced: every comment, blank line, quote style, key
//! order, spacing and line ending around it is the file's own. (Rendering the document back
//! instead normalises line endings.)
//!
//! `replace_engine` sets `backend_kind` and `backend_runtime` of one row. A row that states both
//! keys as text gets each value spliced where it stands, in the quotes the file used. A row that
//! lacks one needs an insertion, which renders the document: only a file the render reproduces
//! (`config::text::survives_a_render`) is edited that way, and a file it does not reproduce
//! (mixed line endings) is refused and nothing is written.
//!
//! A row with a `context` key gets the new total there, in a v1 file and in a schema 2 row
//! alike. A schema 2 row without one is edited through its profile: `context_per_slot` becomes
//! the total divided by the slots when the row's slot policy splits the context (the row's
//! `slot_policy`, else its backend's), and the total itself otherwise. A file without `schema` is
//! never converted: a typed write into it is refused and points at `ib migrate`.

use std::ops::Range;
use std::path::Path;
use std::str::FromStr;

use toml_edit::{Document, DocumentMut, Item, TableLike, Value};

use super::ConfigEditError;
use crate::backend_kind::BackendKind;
use crate::config::schema_v2::SlotPolicy;
use crate::config::text::{model_rows, restore_framing, survives_a_render};

/// The text of `input` with the context of `model` set to `context` tokens (a total): the
/// brief's `set_context`, on text so that the bytes around the value are never re-rendered.
pub(super) fn replace_context(
    input: &str,
    path: &Path,
    model: &str,
    context: u64,
) -> Result<String, ConfigEditError> {
    if context == 0 {
        return Err(ConfigEditError::ZeroContext);
    }
    if u32::try_from(context).is_err() {
        return Err(ConfigEditError::ContextTooLarge);
    }
    let document =
        Document::parse(input).map_err(|error| ConfigEditError::ParseContext(Box::new(error)))?;
    let (span, number) = context_edit(&document, path, model, context)?;
    let mut output = input.to_owned();
    output.replace_range(span, &number.to_string());
    Ok(output)
}

/// Where the whole number to replace sits in the text, and what it becomes. `path` names the file
/// for the refusal of a typed write into a v1 catalog.
fn context_edit(
    document: &Document<&str>,
    path: &Path,
    model: &str,
    context: u64,
) -> Result<(Range<usize>, u64), ConfigEditError> {
    let row = find_row(document, model)?;
    if row.contains_key("context") {
        return Ok((whole_number_span(row, model, "context")?, context));
    }
    let profile = row
        .get("profile")
        .and_then(Item::as_table_like)
        .filter(|profile| profile.contains_key("context_per_slot"))
        .ok_or_else(|| ConfigEditError::NoContextToEdit {
            model: model.to_owned(),
        })?;
    if !document.contains_key("schema") {
        return Err(ConfigEditError::NeedsMigration {
            path: path.to_path_buf(),
        });
    }
    let per_slot = per_slot_context(row, profile, model, context)?;
    Ok((
        whole_number_span(profile, model, "context_per_slot")?,
        per_slot,
    ))
}

/// The one row whose `key` is `model`, whether `models` is an array of tables or an inline array.
fn find_row<'a>(
    document: &'a Document<&str>,
    model: &str,
) -> Result<&'a dyn TableLike, ConfigEditError> {
    let rows = model_rows(&**document);
    let mut named = rows
        .into_iter()
        .filter(|row| row.get("key").and_then(Item::as_str) == Some(model));
    match (named.next(), named.next()) {
        (Some(row), None) => Ok(row),
        _ => Err(ConfigEditError::ModelNotUnique {
            model: model.to_owned(),
        }),
    }
}

/// The backend of a row, as the catalog reader names it: `backend_kind`, else from the label.
fn row_kind(row: &dyn TableLike) -> BackendKind {
    let text = |key| row.get(key).and_then(Item::as_str);
    text("backend_kind")
        .and_then(|name| BackendKind::from_str(name).ok())
        .unwrap_or_else(|| BackendKind::from_legacy_label(text("backend").unwrap_or_default()))
}

/// The `context_per_slot` that makes the row's total `context`: the total divided by the slots
/// where the policy splits the context, the total where it does not.
fn per_slot_context(
    row: &dyn TableLike,
    profile: &dyn TableLike,
    model: &str,
    context: u64,
) -> Result<u64, ConfigEditError> {
    let kind = row_kind(row);
    let policy = match profile.get("slot_policy") {
        Some(item) => item.as_str().and_then(SlotPolicy::from_word),
        None => SlotPolicy::default_for(kind.capabilities().slot_context),
    };
    if policy != Some(SlotPolicy::SplitEvenly) {
        return Ok(context);
    }
    let slots = match profile.get("slots") {
        Some(item) => item
            .as_integer()
            .and_then(|slots| u32::try_from(slots).ok())
            .ok_or_else(|| ConfigEditError::NotAWholeNumber {
                model: model.to_owned(),
                key: "slots",
            })?,
        None => 1,
    };
    if slots == 0 {
        return Err(ConfigEditError::ZeroSlots {
            model: model.to_owned(),
        });
    }
    let args = row
        .get("args")
        .and_then(Item::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let count = kind.capabilities().slot_context.split_factor(slots, &args);
    // Rounded down, so the context the row loads (per slot times slots) never exceeds the total.
    match context / u64::from(count) {
        0 => Err(ConfigEditError::ContextBelowSlots {
            model: model.to_owned(),
            context,
            slots: u64::from(count),
        }),
        per_slot => Ok(per_slot),
    }
}

/// The bytes of the whole number under `key`: the number alone, not the spacing or the comment
/// beside it.
fn whole_number_span(
    table: &dyn TableLike,
    model: &str,
    key: &'static str,
) -> Result<Range<usize>, ConfigEditError> {
    table
        .get(key)
        .filter(|item| item.is_integer())
        .and_then(Item::span)
        .ok_or_else(|| ConfigEditError::NotAWholeNumber {
            model: model.to_owned(),
            key,
        })
}

/// The text of `input` with the row of `model` naming the engine `backend` / `runtime`: the two
/// keys `edit_model` never writes. A row that states both as text gets the values spliced where
/// they stand, in the quotes the file used; a row that lacks one gets them inserted through a
/// render that reproduces the file, and a file the render does not reproduce is refused.
pub(crate) fn replace_engine(
    input: &str,
    model: &str,
    backend: &str,
    runtime: &str,
) -> Result<String, ConfigEditError> {
    let document =
        Document::parse(input).map_err(|error| ConfigEditError::ParseEngine(Box::new(error)))?;
    let row = find_row(&document, model)?;
    if let Some(edits) = engine_splices(input, row, backend, runtime) {
        let mut output = input.to_owned();
        for (span, value) in edits.into_iter().rev() {
            output.replace_range(span, &value);
        }
        return Ok(output);
    }
    let reproducible =
        survives_a_render(input).map_err(|error| ConfigEditError::ParseEngine(Box::new(error)))?;
    if !reproducible {
        return Err(ConfigEditError::RenderNotReproducible);
    }
    let mut document = input
        .parse::<DocumentMut>()
        .map_err(|error| ConfigEditError::ParseEngine(Box::new(error)))?;
    set_engine_of(&mut document, model, backend, runtime)?;
    Ok(restore_framing(input, &document.to_string()))
}

/// The `(span, quoted value)` of both engine keys of `row`, in file order, when the row states
/// both as quoted text; `None` when one of them cannot be spliced, which asks for the render.
fn engine_splices(
    input: &str,
    row: &dyn TableLike,
    backend: &str,
    runtime: &str,
) -> Option<Vec<(Range<usize>, String)>> {
    let mut edits = Vec::new();
    for (key, value) in [("backend_kind", backend), ("backend_runtime", runtime)] {
        let span = row.get(key).and_then(Item::span)?;
        let written = input.get(span.clone())?;
        let quote = written
            .chars()
            .next()
            .filter(|quote| matches!(quote, '"' | '\''))?;
        edits.push((
            span,
            format!("{quote}{}{quote}", escape_value(value, quote)),
        ));
    }
    Some(edits)
}

/// The value's text inside `quote`: a backslash and the quote itself are escaped.
fn escape_value(value: &str, quote: char) -> String {
    let mut text = String::new();
    for ch in value.chars() {
        if ch == '\\' || ch == quote {
            text.push('\\');
        }
        text.push(ch);
    }
    text
}

/// Names the engine of the row whose `key` is `model` in the mutable document: the `models` rows,
/// an array of tables (the catalog's form) or an inline array alike. `find_row` has proven the
/// row exactly one before this runs.
fn set_engine_of(
    document: &mut DocumentMut,
    model: &str,
    backend: &str,
    runtime: &str,
) -> Result<(), ConfigEditError> {
    let named = |row: &dyn TableLike| row.get("key").and_then(Item::as_str) == Some(model);
    let assign = |row: &mut dyn TableLike| {
        row.insert("backend_kind", Item::Value(toml_edit::Value::from(backend)));
        row.insert(
            "backend_runtime",
            Item::Value(toml_edit::Value::from(runtime)),
        );
    };
    let mut found = false;
    match document.get_mut("models") {
        Some(Item::ArrayOfTables(rows)) => {
            for row in rows.iter_mut().filter(|row| named(&**row)) {
                assign(row);
                found = true;
            }
        }
        Some(Item::Value(Value::Array(rows))) => {
            for row in rows
                .iter_mut()
                .filter_map(Value::as_inline_table_mut)
                .filter(|row| named(&**row))
            {
                assign(row);
                found = true;
            }
        }
        _ => {}
    }
    if found {
        return Ok(());
    }
    Err(ConfigEditError::ModelNotUnique {
        model: model.to_owned(),
    })
}
