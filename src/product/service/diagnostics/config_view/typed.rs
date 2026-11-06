//! The walk that applies [`schema`](super::schema) to a catalog: every table is cut to the keys
//! its schema names, every value is kept only when it has the type of its key, and everything else
//! is counted and dropped — without its name, because the name of a key a person typed can be the
//! credential itself. Start at [`Walk::root`].
use super::super::super::scrub::REMOVED;
use super::schema::{Field, ROOT, Ty};
use serde_json::{Map, Number, Value};
use std::path::Path;

/// The longest identifier or label the view keeps.
const MAX_WORD: usize = 96;
/// The longest text value the view keeps.
const MAX_TEXT: usize = 2048;

/// One pass over a catalog, counting what it did not keep.
#[derive(Default)]
pub(super) struct Walk {
    /// Keys the schema does not name, and values that are not of their key's type.
    pub(super) left_out: usize,
}

impl Walk {
    /// The typed view of the catalog `root`.
    pub(super) fn root(&mut self, root: &toml::Table) -> Map<String, Value> {
        self.table(root, &ROOT)
    }

    fn table(&mut self, table: &toml::Table, fields: &[Field]) -> Map<String, Value> {
        let mut out = Map::new();
        for (key, value) in table {
            let Some((_, ty)) = fields.iter().find(|(name, _)| name == key) else {
                self.left_out += 1;
                continue;
            };
            if let Some(kept) = self.value(value, *ty) {
                out.insert(key.clone(), kept);
            }
        }
        out
    }

    /// `value` as `ty` holds it, or `None` (counted) when it is of another type.
    fn value(&mut self, value: &toml::Value, ty: Ty) -> Option<Value> {
        let kept = match ty {
            Ty::Table(fields) => value.as_table().map(|table| self.object(table, fields)),
            Ty::Named(fields) => value.as_table().map(|table| self.named(table, fields)),
            Ty::Rows(fields) => value.as_array().map(|rows| self.rows(rows, fields)),
            Ty::LabelOrTable(fields) => match value {
                toml::Value::Table(table) => Some(self.object(table, fields)),
                other => scalar(other, Ty::Label),
            },
            Ty::Words | Ty::Texts | Ty::ClosedList(_) => {
                value.as_array().map(|items| self.list(items, ty))
            }
            other => scalar(value, other),
        };
        if kept.is_none() {
            self.left_out += 1;
        }
        kept
    }

    fn object(&mut self, table: &toml::Table, fields: &[Field]) -> Value {
        Value::Object(self.table(table, fields))
    }

    /// A table of tables whose names are the person's: a name that is not an identifier is replaced.
    fn named(&mut self, tables: &toml::Table, fields: &[Field]) -> Value {
        let mut out = Map::new();
        for (name, entry) in tables {
            let Some(table) = entry.as_table() else {
                self.left_out += 1;
                continue;
            };
            let shown = if is_word(name) {
                name.clone()
            } else {
                REMOVED.to_owned()
            };
            let kept = self.object(table, fields);
            out.insert(unique(&out, shown), kept);
        }
        Value::Object(out)
    }

    /// A list of strings of the element type of `ty`; an element of another type is dropped.
    fn list(&mut self, items: &[toml::Value], ty: Ty) -> Value {
        let element = match ty {
            Ty::Words => Ty::Word,
            Ty::ClosedList(words) => Ty::Closed(words),
            _ => Ty::Text,
        };
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            match scalar(item, element) {
                Some(kept) => out.push(kept),
                None => self.left_out += 1,
            }
        }
        Value::Array(out)
    }

    fn rows(&mut self, rows: &[toml::Value], fields: &[Field]) -> Value {
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            match row.as_table() {
                Some(table) => out.push(self.object(table, fields)),
                None => self.left_out += 1,
            }
        }
        Value::Array(out)
    }
}

/// `key`, or `key#2`, `key#3`, … when `out` has it: two names that were replaced stay two entries.
fn unique(out: &Map<String, Value>, key: String) -> String {
    if !out.contains_key(&key) {
        return key;
    }
    (2..)
        .map(|n| format!("{key}#{n}"))
        .find(|candidate| !out.contains_key(candidate))
        .unwrap_or(key)
}

/// A value of a scalar type, or `None` when `value` is not of it. A string that is of the right
/// type but not of the right shape (an identifier with an `@` in it) is replaced, not dropped, so
/// the view shows that something was there.
fn scalar(value: &toml::Value, ty: Ty) -> Option<Value> {
    match (ty, value) {
        (Ty::Bool, toml::Value::Boolean(flag)) => Some(Value::Bool(*flag)),
        (Ty::Int, toml::Value::Integer(number)) => Some(Value::from(*number)),
        (Ty::Decimal, _) => decimal(value),
        (Ty::IntOrWord, toml::Value::Integer(number)) => Some(Value::from(*number)),
        (Ty::FileName, toml::Value::String(text)) => Some(Value::String(file_name(text))),
        (_, toml::Value::String(text)) => text_of(text, ty).map(Value::String),
        _ => None,
    }
}

/// A string under a string type: kept when it has the shape of the type, replaced when it has not.
fn text_of(text: &str, ty: Ty) -> Option<String> {
    let fits = match ty {
        Ty::Word | Ty::IntOrWord => is_word(text),
        Ty::Label => is_label(text),
        Ty::Csv => is_csv(text),
        Ty::Text => text.chars().count() <= MAX_TEXT,
        Ty::Closed(words) => words.contains(&text),
        _ => return None,
    };
    Some(if fits {
        text.to_owned()
    } else {
        REMOVED.to_owned()
    })
}

/// A decimal: a TOML number, or a string that is digits, a point, a sign and an exponent.
fn decimal(value: &toml::Value) -> Option<Value> {
    match value {
        toml::Value::Integer(number) => Some(Value::from(*number)),
        toml::Value::Float(number) => Number::from_f64(*number).map(Value::Number),
        toml::Value::String(text) => {
            let spelled = !text.is_empty()
                && text.len() <= 24
                && text
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, '.' | '+' | '-' | 'e' | 'E'));
            Some(Value::String(if spelled {
                text.clone()
            } else {
                REMOVED.to_owned()
            }))
        }
        _ => None,
    }
}

/// An identifier: letters, digits and `._:/+-`, not empty, not long.
fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text.chars().count() <= MAX_WORD
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | ':' | '/' | '+' | '-'))
}

/// A label: an identifier that may also hold spaces and `=,()`.
fn is_label(text: &str) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= MAX_WORD
        && text.chars().all(|c| {
            c.is_alphanumeric()
                || matches!(
                    c,
                    '.' | '_' | ':' | '/' | '+' | '-' | '=' | ',' | '(' | ')' | ' '
                )
        })
}

/// A comma-separated list of identifiers.
fn is_csv(text: &str) -> bool {
    !text.trim().is_empty() && text.split(',').map(str::trim).all(is_word)
}

/// The last component of a path; a path with none is replaced.
fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(
        || REMOVED.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}
