//! Migrating a v1 catalog text to schema 2: `schema = 2` goes in front, the values named by a
//! rename table are replaced, and every other byte of the file is the file's own. The function is
//! pure (text in, text out); `ib migrate` reads and writes the files.
//!
//! Nothing is rewritten that has to stay: each row keeps its `args` and its comments, and a
//! value is replaced by its position in the text, not by rendering the document. A rename is data
//! supplied at run time (`runtime_mode_profile:OLD=NEW`): the reader accepts no alias, so a
//! catalog that spells a profile another way migrates only when it is told what to call it. The
//! result must load as a catalog, and the file must survive a render byte for byte (`text`), the
//! condition under which the editor can later insert keys into it.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;
use std::str::FromStr;

use toml_edit::{Document, Item, TableLike, TomlError};

use super::text::{model_rows, survives_a_render};
use super::{ConfigError, parse_config};
use crate::ident::{self, IdentError, IdentKind, MAX_KEY_BYTES};

/// A key of a model row whose value a rename table may change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum RenameKey {
    RuntimeModeProfile,
}

impl RenameKey {
    pub(crate) const ALL: [Self; 1] = [Self::RuntimeModeProfile];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::RuntimeModeProfile => "runtime_mode_profile",
        }
    }
}

impl FromStr for RenameKey {
    type Err = MigrateError;

    fn from_str(key: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|known| known.as_str() == key)
            .ok_or_else(|| MigrateError::UnknownRenameKey {
                key: key.to_owned(),
            })
    }
}

/// The values to rename, by key: `from` becomes `to` wherever a row has `from` under that key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RenameTable {
    rules: BTreeMap<(RenameKey, String), String>,
}

impl RenameTable {
    /// The table of `--rename KEY:OLD=NEW` specs. `NEW` is checked like a catalog key, so it can
    /// be written into the file as it is.
    pub(crate) fn from_specs(specs: &[String]) -> Result<Self, MigrateError> {
        let mut rules = BTreeMap::new();
        for spec in specs {
            let bad = || MigrateError::BadRename { spec: spec.clone() };
            let (key, change) = spec.split_once(':').ok_or_else(bad)?;
            let (from, to) = change.split_once('=').ok_or_else(bad)?;
            if from.is_empty() {
                return Err(bad());
            }
            let key = key.parse::<RenameKey>()?;
            ident::validate(IdentKind::Key("rename target"), to, MAX_KEY_BYTES).map_err(
                |source| MigrateError::RenameTarget {
                    target: to.to_owned(),
                    source,
                },
            )?;
            let previous = rules.insert((key, from.to_owned()), to.to_owned());
            if previous.is_some_and(|earlier| earlier != to) {
                return Err(MigrateError::ConflictingRename {
                    key: key.as_str(),
                    from: from.to_owned(),
                });
            }
        }
        Ok(Self { rules })
    }

    /// Every rule, as (key, from, to).
    fn rules(&self) -> impl Iterator<Item = (RenameKey, &str, &str)> {
        self.rules
            .iter()
            .map(|((key, from), to)| (*key, from.as_str(), to.as_str()))
    }

    fn target(&self, key: RenameKey, value: &str) -> Option<&str> {
        self.rules.get(&(key, value.to_owned())).map(String::as_str)
    }
}

/// A rename of the table and how many rows it changed: `from` became `to` in `rows` rows, none
/// when nothing had the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AppliedRename {
    pub(crate) key: RenameKey,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) rows: usize,
}

/// Something in the catalog that is read relative to the file that holds it, so that the same
/// bytes in another directory mean another place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PathUse {
    /// A path setting that is not absolute (`settings.model_dir`, `backends.llama-cpp.program`).
    Relative { place: String, value: String },
    /// A row that puts `${config_dir}` in its arguments.
    ConfigDir { model: String },
}

impl std::fmt::Display for PathUse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Relative { place, value } => {
                write!(
                    formatter,
                    "{place} = \"{value}\" is relative to the catalog"
                )
            }
            Self::ConfigDir { model } => {
                write!(
                    formatter,
                    "model `{model}` uses ${{config_dir}} in its arguments"
                )
            }
        }
    }
}

/// The migrated text and what was done to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Migration {
    pub(crate) text: String,
    /// How many `[[models]]` rows the catalog has.
    pub(crate) rows: usize,
    /// One entry per rule of the table, in key order; `rows` is 0 for a rule that matched nothing.
    pub(crate) renames: Vec<AppliedRename>,
    /// The rows no rename changed: byte for byte as they were.
    pub(crate) untouched_rows: usize,
    /// What the catalog resolves beside itself, for a caller that puts it in another directory.
    pub(crate) path_uses: Vec<PathUse>,
}

/// Why a catalog could not be migrated.
#[derive(Debug, thiserror::Error)]
pub(crate) enum MigrateError {
    #[error("parse catalog: {0}")]
    Parse(#[source] Box<TomlError>),
    #[error(
        "the catalog already has a `schema` key: only a v1 catalog, which has none, is migrated"
    )]
    AlreadyMigrated,
    #[error("unknown rename key `{key}`; the keys are runtime_mode_profile")]
    UnknownRenameKey { key: String },
    #[error("expected --rename KEY:OLD=NEW, got `{spec}`")]
    BadRename { spec: String },
    #[error("rename target `{target}`: {source}")]
    RenameTarget {
        target: String,
        #[source]
        source: IdentError,
    },
    #[error("`{from}` is renamed to two different values of {key}")]
    ConflictingRename { key: &'static str, from: String },
    #[error(
        "the catalog would not come back byte for byte from a rewrite (mixed line endings, or a multi-line string whose line endings differ from the file's); make them uniform first"
    )]
    NotRewritable,
    /// The catalog as it is, once renamed and before it is migrated: the line numbers are the
    /// file's own.
    #[error("the catalog would not load once renamed: {0}")]
    NotLoadable(#[source] Box<ConfigError>),
    /// The migrated text; it only differs by `schema = 2`, so this is a bug if it ever shows.
    #[error("the migrated catalog would not load: {0}")]
    MigratedNotLoadable(#[source] Box<ConfigError>),
}

/// `text`, a v1 catalog, as a schema 2 catalog with the renames of `renames` applied.
pub(crate) fn migrate_v1_to_v2(
    text: &str,
    renames: &RenameTable,
) -> Result<Migration, MigrateError> {
    let document = Document::parse(text).map_err(|error| MigrateError::Parse(Box::new(error)))?;
    if document.contains_key("schema") {
        return Err(MigrateError::AlreadyMigrated);
    }
    if !survives_a_render(text).map_err(|error| MigrateError::Parse(Box::new(error)))? {
        return Err(MigrateError::NotRewritable);
    }
    let plan = rename_plan(&document, renames);
    let renamed = apply(text, plan.edits);
    // The v1 reader first, on the text as the file has it: its refusals cite the file's lines, and
    // a file that was never a valid v1 catalog (a profile without `schema`) is not blessed here.
    parse_config(&renamed).map_err(|error| MigrateError::NotLoadable(Box::new(error)))?;
    let migrated = with_schema(&renamed);
    parse_config(&migrated).map_err(|error| MigrateError::MigratedNotLoadable(Box::new(error)))?;
    Ok(Migration {
        text: migrated,
        rows: plan.rows,
        renames: plan.applied,
        untouched_rows: plan.untouched,
        path_uses: path_uses(&document),
    })
}

/// A replacement of the bytes at `span` by `text`.
struct Edit {
    span: Range<usize>,
    text: String,
}

/// What the renames do to the rows of a catalog.
struct RenamePlan {
    edits: Vec<Edit>,
    applied: Vec<AppliedRename>,
    rows: usize,
    /// The rows no rename changes.
    untouched: usize,
}

fn rename_plan(document: &Document<&str>, renames: &RenameTable) -> RenamePlan {
    let source: &str = document.raw();
    let rows = model_rows(&**document);
    let mut edits = Vec::new();
    let mut counts: BTreeMap<(RenameKey, &str), usize> = BTreeMap::new();
    let mut changed_rows = 0;
    for row in &rows {
        let mut changed = false;
        for key in RenameKey::ALL {
            let Some(item) = row.get(key.as_str()) else {
                continue;
            };
            let Some(from) = item.as_str() else { continue };
            let (Some(to), Some(span)) = (renames.target(key, from), item.span()) else {
                continue;
            };
            edits.push(Edit {
                text: requoted(&source[span.clone()], to),
                span,
            });
            *counts.entry((key, from)).or_default() += 1;
            changed = true;
        }
        changed_rows += usize::from(changed);
    }
    let applied = renames
        .rules()
        .map(|(key, from, to)| AppliedRename {
            key,
            from: from.to_owned(),
            to: to.to_owned(),
            rows: counts.get(&(key, from)).copied().unwrap_or(0),
        })
        .collect();
    RenamePlan {
        edits,
        applied,
        rows: rows.len(),
        untouched: rows.len() - changed_rows,
    }
}

/// `to` written with the quotes the old value had (`"x"`, `'x'`, and the triple forms).
fn requoted(old: &str, to: &str) -> String {
    let quote = old
        .chars()
        .next()
        .filter(|first| matches!(first, '"' | '\''))
        .unwrap_or('"');
    let fence = if old.starts_with(&quote.to_string().repeat(3)) {
        quote.to_string().repeat(3)
    } else {
        quote.to_string()
    };
    format!("{fence}{to}{fence}")
}

/// `text` with the edits applied.
fn apply(text: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.span.start));
    let mut output = text.to_owned();
    for edit in edits {
        output.replace_range(edit.span, &edit.text);
    }
    output
}

/// `text` with `schema = 2` in front, after a byte order mark if there is one, in the line ending
/// the file uses.
fn with_schema(text: &str) -> String {
    let mark = if text.starts_with('\u{feff}') {
        '\u{feff}'.len_utf8()
    } else {
        0
    };
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut output = text.to_owned();
    output.insert_str(mark, &format!("schema = 2{eol}{eol}"));
    output
}

/// The keys of `[settings]` and of a row that name a path resolved beside the catalog.
const SETTINGS_PATHS: [&str; 5] = [
    "model_dir",
    "prompt_cache_stage_dir",
    "llama_cpp_dir",
    "vllm_bin",
    "ninfer_bin",
];

/// What in the catalog is read relative to the file that holds it: relative path settings and
/// runtime paths, and the rows that use `${config_dir}`. (`~` and absolute paths are not.)
fn path_uses(document: &Document<&str>) -> Vec<PathUse> {
    let relative = |table: &dyn TableLike, prefix: &str, keys: &[&str]| {
        keys.iter()
            .filter_map(|key| {
                let value = table.get(key)?.as_str()?;
                (!value.starts_with('~') && !Path::new(value).is_absolute()).then(|| {
                    PathUse::Relative {
                        place: format!("{prefix}.{key}"),
                        value: value.to_owned(),
                    }
                })
            })
            .collect::<Vec<_>>()
    };
    let mut uses = Vec::new();
    if let Some(settings) = document.get("settings").and_then(Item::as_table_like) {
        uses.extend(relative(settings, "settings", &SETTINGS_PATHS));
    }
    if let Some(backends) = document.get("backends").and_then(Item::as_table_like) {
        for (id, runtime) in backends.iter() {
            if let Some(runtime) = runtime.as_table_like() {
                uses.extend(relative(
                    runtime,
                    &format!("backends.{id}"),
                    &["program", "runtime_dir"],
                ));
            }
        }
    }
    for row in model_rows(&**document) {
        let key = row.get("key").and_then(Item::as_str).unwrap_or_default();
        uses.extend(relative(row, &format!("model `{key}`"), &["llama_cpp_dir"]));
        let uses_config_dir = row
            .get("args")
            .and_then(Item::as_array)
            .is_some_and(|args| {
                args.iter()
                    .filter_map(|arg| arg.as_str())
                    .any(|arg| arg.contains("${config_dir}"))
            });
        if uses_config_dir {
            uses.push(PathUse::ConfigDir {
                model: key.to_owned(),
            });
        }
    }
    uses
}
