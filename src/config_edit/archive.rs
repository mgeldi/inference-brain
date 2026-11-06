//! Writing the archived state of a row into the catalog text, and taking it out again: the two
//! edits the archive actions make, on the file's own bytes.
//!
//! A row keeps every line it had. The archived state is a **sub-table of one row**
//! (`[models.archive]`), and an origin is a second one (`[models.source]`), so the edit adds a
//! header and its keys at the end of that one row's block and touches no other byte. Inserting a
//! key needs the document rendered, and a render normalises line endings, so the render is guarded
//! the way `replace_engine` guards it: the file is rendered once first, and a text whose render is
//! not the text (`config::text::survives_a_render`) is refused with `RenderNotReproducible` and
//! nothing is written. What the render produces is given back the file's byte order mark and line
//! endings (`restore_framing`).
//!
//! Every write is whole-row: a row that already carries the table has its values replaced, never a
//! second table added. A model that is not in the file, or is in it twice, is `ModelNotUnique` —
//! the refusal the other row edits make, since writing one card's state into two rows is the worse
//! bug. A row of an inline `models = [ { … } ]` array takes the sub-table **inline**, which is the
//! same TOML value in the other spelling.

use toml_edit::{DocumentMut, InlineTable, Item, Table, TableLike, Value};

use super::ConfigEditError;
use crate::config::text::{model_rows, restore_framing, survives_a_render};

/// The archived state of one row, as the text is to state it.
pub(crate) struct ArchiveWrite<'a> {
    /// The row's key.
    pub(crate) model: &'a str,
    /// When it happened, as UTC RFC 3339 to the whole second.
    pub(crate) archived_at: &'a str,
    /// The bytes that were deleted; `0` when nothing was.
    pub(crate) freed_bytes: u64,
    /// The origin to record beside it, when the owner confirmed one.
    pub(crate) source: Option<SourceWrite<'a>>,
}

/// The origin of one row, as the text is to state it: `[models.source]`.
pub(crate) struct SourceWrite<'a> {
    /// The repository as `owner/name`.
    pub(crate) repo: &'a str,
    /// The commit or tag it was taken at, when one is known.
    pub(crate) revision: Option<&'a str>,
    /// The paths inside the repository.
    pub(crate) files: &'a [String],
    /// The SHA-256 of each file, in the order of `files`; empty when none is recorded.
    pub(crate) sha256: &'a [String],
}

/// `input` with `[models.archive]` written into each row of `writes`, and `[models.source]` into
/// every row whose write carries an origin. One render for all of them, which is what makes the
/// bulk action one write.
pub(crate) fn set_archive(
    input: &str,
    writes: &[ArchiveWrite<'_>],
) -> Result<String, ConfigEditError> {
    if writes.is_empty() {
        return Ok(input.to_owned());
    }
    let mut document = renderable(input)?;
    for write in writes {
        let mut archive = Table::new();
        archive.insert("archived_at", Item::Value(Value::from(write.archived_at)));
        archive.insert("freed_bytes", Item::Value(bytes_value(write.freed_bytes)));
        let source = write.source.as_ref().map(source_table);
        let mut row = named_row_mut(&mut document, write.model)?;
        row.set("archive", archive);
        if let Some(source) = source {
            row.set("source", source);
        }
    }
    Ok(restore_framing(input, &document.to_string()))
}

/// `input` with `[models.archive]` taken out of the row `model`: the card is a live model again.
/// `[models.source]` stays — the origin a card recorded is a fact about where its weights came
/// from, not a note that expires with the archive.
pub(crate) fn clear_archive(input: &str, model: &str) -> Result<String, ConfigEditError> {
    let mut document = renderable(input)?;
    let mut row = named_row_mut(&mut document, model)?;
    row.remove("archive");
    Ok(restore_framing(input, &document.to_string()))
}

/// The `[models.source]` table of `source`: the repository, the revision when one is known, the
/// files, and the digests when any were recorded.
fn source_table(source: &SourceWrite<'_>) -> Table {
    let mut table = Table::new();
    table.insert("repo", Item::Value(Value::from(source.repo)));
    if let Some(revision) = source.revision {
        table.insert("revision", Item::Value(Value::from(revision)));
    }
    table.insert(
        "files",
        Item::Value(Value::from_iter(
            source.files.iter().map(|file| Value::from(file.clone())),
        )),
    );
    if !source.sha256.is_empty() {
        table.insert(
            "sha256",
            Item::Value(Value::from_iter(
                source
                    .sha256
                    .iter()
                    .map(|digest| Value::from(digest.clone())),
            )),
        );
    }
    table
}

/// The bytes a write reports, as the whole number the file states: a count that does not fit an
/// `i64` is the largest the file can state (no real disk reaches it, and a refusal to write a
/// 16-exabyte byte count is not a fact anyone can act on).
fn bytes_value(bytes: u64) -> Value {
    Value::from(i64::try_from(bytes).unwrap_or(i64::MAX))
}

/// The document of `input`, when rendering it gives `input` back: the guard every insert of this
/// module needs, taken before anything is touched.
fn renderable(input: &str) -> Result<DocumentMut, ConfigEditError> {
    let reproducible =
        survives_a_render(input).map_err(|error| ConfigEditError::ArchiveEdit(Box::new(error)))?;
    if !reproducible {
        return Err(ConfigEditError::RenderNotReproducible);
    }
    input
        .parse::<DocumentMut>()
        .map_err(|error| ConfigEditError::ArchiveEdit(Box::new(error)))
}

/// The one row whose `key` is `model`, in the shape the file has it: a table of the `[[models]]`
/// array of tables (the catalog's own form), or an inline table of an inline `models` array. A key
/// no row carries, or one two rows carry, is `ModelNotUnique`: writing one card's state into two
/// rows is the worse bug, and writing it into none is a silent loss.
fn named_row_mut<'a>(
    document: &'a mut DocumentMut,
    model: &str,
) -> Result<RowTarget<'a>, ConfigEditError> {
    let not_unique = || ConfigEditError::ModelNotUnique {
        model: model.to_owned(),
    };
    let named = model_rows(&**document)
        .into_iter()
        .filter(|row| names(*row, model))
        .count();
    if named != 1 {
        return Err(not_unique());
    }
    let found = match document.get_mut("models") {
        Some(Item::ArrayOfTables(rows)) => rows
            .iter_mut()
            .find(|row| names(&**row, model))
            .map(RowTarget::Table),
        Some(Item::Value(Value::Array(rows))) => rows
            .iter_mut()
            .filter_map(Value::as_inline_table_mut)
            .find(|row| row.get("key").and_then(Value::as_str) == Some(model))
            .map(RowTarget::Inline),
        _ => None,
    };
    found.ok_or_else(not_unique)
}

/// Whether the row's `key` is `model`.
fn names(row: &dyn TableLike, model: &str) -> bool {
    row.get("key")
        .and_then(Item::as_str)
        .is_some_and(|key| key == model)
}

/// One row of `models`, in the shape the file has it. Both spellings take a sub-table; the inline
/// one writes it inline, which is the same TOML value.
enum RowTarget<'a> {
    Table(&'a mut Table),
    Inline(&'a mut InlineTable),
}

impl RowTarget<'_> {
    /// Adds `key` as a sub-table of the row, replacing the row's value of that key when it has one.
    fn set(&mut self, key: &str, table: Table) {
        match self {
            Self::Table(row) => {
                (*row).insert(key, Item::Table(table));
            }
            Self::Inline(row) => {
                (*row).insert(key, Value::InlineTable(inline_of(table)));
            }
        }
    }

    /// Takes `key` out of the row.
    fn remove(&mut self, key: &str) {
        match self {
            Self::Table(row) => {
                row.remove(key);
            }
            Self::Inline(row) => {
                row.remove(key);
            }
        }
    }
}

/// A table as an inline table: the values of its entries, which is all these writes put in one.
fn inline_of(table: Table) -> InlineTable {
    let mut inline = InlineTable::new();
    for (name, item) in table.into_iter() {
        if let Item::Value(value) = item {
            inline.insert(name, value);
        }
    }
    inline
}
