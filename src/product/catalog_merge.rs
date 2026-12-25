//! An edit of the catalog written into the text a person wrote: only what differs is replaced, and
//! the comments, the order of the keys and the spacing of the rest stay as they are.
//!
//! The edits of `catalog` work on the parsed document, which has no comments and sorts its keys.
//! [`merge`] compares that document with the one the text holds and carries the differences over.
//! What it makes is parsed again before it is used: a text that does not say exactly what the edit
//! wanted is thrown away and the plain rendering is written, so a shape this module does not know
//! costs comments and never a value.

use crate::config::text::restore_framing;
use toml::{Value, map::Map};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, TableLike};

type Fields = Map<String, Value>;

/// `text` with the values of `wanted`; `None` when it cannot be said in the text's own form.
pub(super) fn merge(text: &str, wanted: &Value) -> Option<String> {
    let old = text.parse::<toml::Table>().ok()?;
    let mut document = text.parse::<DocumentMut>().ok()?;
    merge_table(document.as_table_mut(), &old, wanted.as_table()?);
    let merged = restore_framing(text, &document.to_string());
    let said = merged.parse::<toml::Table>().ok()?;
    (&said == wanted.as_table()?).then_some(merged)
}

fn merge_table(target: &mut dyn TableLike, old: &Fields, new: &Fields) {
    for name in old.keys().filter(|name| !new.contains_key(*name)) {
        target.remove(name);
    }
    for (name, value) in new {
        let before = old.get(name);
        if before == Some(value) {
            continue;
        }
        let merged = match (target.get_mut(name), before) {
            (Some(item), Some(before)) => merge_item(item, before, value),
            _ => false,
        };
        if !merged {
            target.insert(name, item_of(value));
        }
    }
}

/// Carries `new` into `item`; `false` when the two have no form in common and the item is to be
/// replaced.
fn merge_item(item: &mut Item, old: &Value, new: &Value) -> bool {
    match (old, new) {
        (Value::Table(old), Value::Table(new)) => item.as_table_like_mut().is_some_and(|table| {
            merge_table(table, old, new);
            true
        }),
        (Value::Array(old), Value::Array(new)) if item.is_array_of_tables() => item
            .as_array_of_tables_mut()
            .is_some_and(|rows| merge_rows(rows, old, new)),
        _ => match (item.as_value_mut(), value_of(new)) {
            (Some(value), Some(mut next)) => {
                // the comment behind a value is part of what surrounds it
                *next.decor_mut() = value.decor().clone();
                *value = next;
                true
            }
            _ => false,
        },
    }
}

/// The rows of `[[models]]`, matched by their `key`. Rows that changed places have no text to keep.
fn merge_rows(rows: &mut ArrayOfTables, old: &[Value], new: &[Value]) -> bool {
    let key = |row: &Value| row.get("key").and_then(Value::as_str).map(str::to_owned);
    let kept: Vec<usize> = (0..old.len())
        .filter(|index| new.iter().any(|row| key(row) == key(&old[*index])))
        .collect();
    let in_order = kept.len() <= new.len()
        && kept
            .iter()
            .zip(new)
            .all(|(index, row)| key(row).is_some() && key(row) == key(&old[*index]));
    if !in_order || rows.len() != old.len() {
        return false;
    }
    for index in (0..old.len()).rev().filter(|index| !kept.contains(index)) {
        rows.remove(index);
    }
    for (place, (index, row)) in kept.iter().zip(new).enumerate() {
        if let (Some(target), Some(old), Some(new)) =
            (rows.get_mut(place), old[*index].as_table(), row.as_table())
        {
            merge_table(target, old, new);
        }
    }
    for row in new.iter().skip(kept.len()).filter_map(Value::as_table) {
        rows.push(table_of(row));
    }
    true
}

/// `value` as a new item: a table under its own head, a list of tables as rows, the rest in line.
fn item_of(value: &Value) -> Item {
    match value {
        Value::Table(fields) => Item::Table(table_of(fields)),
        Value::Array(rows) if !rows.is_empty() && rows.iter().all(Value::is_table) => {
            let tables = rows.iter().filter_map(Value::as_table).map(table_of);
            Item::ArrayOfTables(tables.collect())
        }
        _ => value_of(value).map_or(Item::None, Item::Value),
    }
}

fn table_of(fields: &Fields) -> Table {
    let mut table = Table::new();
    for (name, value) in fields {
        table.insert(name, item_of(value));
    }
    table
}

fn value_of(value: &Value) -> Option<toml_edit::Value> {
    value.to_string().parse().ok()
}
