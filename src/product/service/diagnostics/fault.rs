//! What is wrong with a configuration, said without a word of it. A parse or a refusal of the
//! catalog is worded by its parser, and the parser quotes the line it could not read — a key
//! pasted without its quotes, a value under a name the schema does not know — which is exactly
//! the text a person must not hand out. So those words are never put in the package. A fault is its
//! **kind**, the **role of the file** it is in and, when the parser says where, the **line and the
//! column**. Start at [`Fault::of_text`].
//!
//! The same reduction applies to the daemon's own account of a configuration it refused
//! (`status.configuration.last_error`): [`reduce_daemon_error`] keeps the position a TOML parser
//! gave and nothing else.
use crate::config::{ConfigError, parse_config};
use crate::product::{CatalogError, catalog};
use serde_json::{Map, Value, json};
use std::ops::Range;

/// The role of the file every fault here is in: the product's catalog.
const FILE: &str = "catalog";

/// Where in the text a parser stopped, counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Location {
    line: usize,
    column: usize,
}

impl Location {
    /// The line and the column of the byte offset the parser's span begins at.
    fn of(text: &str, span: Option<Range<usize>>) -> Option<Self> {
        let before = text.get(..span?.start)?;
        Some(Self {
            line: before.matches('\n').count() + 1,
            column: before
                .rsplit('\n')
                .next()
                .map_or(0, |last| last.chars().count())
                + 1,
        })
    }
}

/// Why a catalog does not run, as a kind and a place.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Fault {
    /// The catalog file could not be read.
    Unreadable,
    /// The text is not TOML.
    Syntax(Option<Location>),
    /// It is TOML the typed catalog refuses: an unknown key, a value of the wrong type.
    Schema(Option<Location>),
    /// It reads, and a rule across its rows or its values refuses it.
    Invalid,
    /// It holds no model yet.
    NoModel,
    /// It reads; the configuration check (the inventory of weights and programs) failed.
    Check,
}

impl Fault {
    /// Why the catalog text `raw` does not run: [`Fault::Check`] when it reads fine and the check
    /// that ran on it failed nevertheless.
    pub(super) fn of_text(raw: &str) -> Self {
        match catalog::document(raw) {
            Err(error) => Self::of_catalog_error(raw, &error),
            Ok(document) if !document.configured => Self::NoModel,
            Ok(_) => match parse_config(raw) {
                Err(error) => Self::of_config_error(raw, &error),
                Ok(_) => Self::Check,
            },
        }
    }

    /// The fault of an error of the catalog editor's own parse of `raw`.
    pub(super) fn of_catalog_error(raw: &str, error: &CatalogError) -> Self {
        match error {
            CatalogError::Parse(source) | CatalogError::TomlSyntax(source) => {
                Self::Syntax(Location::of(raw, source.span()))
            }
            _ => Self::Invalid,
        }
    }

    fn of_config_error(raw: &str, error: &ConfigError) -> Self {
        match error {
            ConfigError::Toml(source)
            | ConfigError::SchemaBelowTable { source }
            | ConfigError::KeyBelowProfile { source } => {
                Self::Schema(Location::of(raw, source.span()))
            }
            _ => Self::Invalid,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::Unreadable => "unreadable",
            Self::Syntax(_) => "syntax",
            Self::Schema(_) => "schema",
            Self::Invalid => "invalid",
            Self::NoModel => "no_model",
            Self::Check => "check",
        }
    }

    fn location(&self) -> Option<Location> {
        match self {
            Self::Syntax(place) | Self::Schema(place) => *place,
            _ => None,
        }
    }

    /// The typed summary: `{"kind", "file", "line", "column"}`, the last two when known.
    pub(super) fn to_value(&self) -> Value {
        summary(self.kind(), self.location())
    }
}

fn summary(kind: &str, place: Option<Location>) -> Value {
    let mut map = Map::new();
    map.insert("kind".to_owned(), json!(kind));
    map.insert("file".to_owned(), json!(FILE));
    if let Some(Location { line, column }) = place {
        map.insert("line".to_owned(), json!(line));
        map.insert("column".to_owned(), json!(column));
    }
    Value::Object(map)
}

/// `status.configuration.last_error`, when the daemon reported one, replaced by its typed summary:
/// the kind `toml` and the position when the daemon's words carry a TOML parser's `line N, column
/// M`, the kind `refused` otherwise — never the words.
pub(super) fn reduce_daemon_error(status: &mut Value) {
    let Some(slot) = status.pointer_mut("/configuration/last_error") else {
        return;
    };
    let Some(words) = slot.as_str() else {
        return;
    };
    let place = position(words);
    *slot = summary(if place.is_some() { "toml" } else { "refused" }, place);
}

/// The `line N, column M` of a TOML parser's message.
fn position(words: &str) -> Option<Location> {
    let (_, after) = words.split_once("line ")?;
    let (line, rest) = number(after)?;
    let (column, _) = number(rest.strip_prefix(", column ")?)?;
    Some(Location { line, column })
}

/// The decimal number the text begins with, and the text after it.
fn number(text: &str) -> Option<(usize, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, rest) = text.split_at(end);
    Some((digits.parse().ok()?, rest))
}

#[cfg(test)]
mod tests;
