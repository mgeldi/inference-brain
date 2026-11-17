//! The catalog text of a typed profile edit: the row's `args` without the tokens a lift moved into
//! the profile, the profile fields the lift set, and the row's `context` key when the profile now
//! states it. Everything else in the file stays as it is. The engine is shared by the three doors
//! that apply an edit: `ib profile set` writes the result through `config_edit`, the desktop
//! preview of `desktop::preview` only shows it, and the product service writes it through the
//! catalog binding (`product::service`). Nothing here writes a file.
//!
//! The edit inserts keys and tables, so it renders the document and puts the file's own framing
//! back (`config::text::restore_framing`): the byte order mark, the line endings, a last line left
//! open. That is only exact for a file the render reproduces, which is checked before anything is
//! edited (`survives_a_render`); a file it does not reproduce (mixed line endings) is refused and
//! the caller writes nothing. A token leaves `args` with its own whitespace and keeps every
//! comment: a comment that sat beside a removed token moves to the next token that stays, on a
//! line of its own, where the removed ones were.
//!
//! An edit that only gives a field the file already states another value is not a render at all:
//! the value is replaced where it stands, by its position in the text (`splice`), in the quotes
//! the file used, and every other byte is the file's own, whatever its line endings are.
//!
//! The values come from the lift, in the profile's words: a whole number is written as a number
//! (a count has one spelling, and so has a decimal's whole part) and any other word as a string
//! (`Spelling::Plain`). A field that holds a switch takes `on` and `off` as TOML booleans
//! (`Spelling::Switch`); the table of cells does not say which fields those are, so `candidate`
//! writes one spelling, reads the text back, and writes the other when that does not read back.
//!
//! A field can also leave the row (`lift_all_with`, on `launch::lift::unset`): its raw occurrences go
//! out of `args` like a lifted token, and its typed key is taken out of the profile, a table left
//! without a key going with it and a profile left without a field too; the other bytes stay. Such a
//! write has no words and is never a value spliced where it stands.
//!
//! The same path works on a list of edits, one after the other, each on the row as the last left
//! it. `apply` is the whole typed edit for the two doors that write: `ib profile set` and the
//! product service's `ProductAction::ApplyProfileEdits` both call it, and the desktop preview,
//! which needs the lifted row itself to build its answer, calls its two steps apart (`lift_all`
//! and `candidate_text`) and never `apply`, so it has no schema gate: it shows what an edit would
//! do to the text. A file that carries no `schema` key is the v1 form, and `apply` refuses it: the
//! migration is the CLI's (`config::migrate`, `ib migrate`), and nothing here converts a file.
//!
//! What a writer checks before it writes is here too, so the doors cannot drift: `require_schema_2`
//! (the v1 refusal), `require_effect` (an edit of a row another layer redefines changes a file and
//! nothing the daemon runs) and `catalog_revision` (the name of the text a preview was made from,
//! which a writer compares with the file it reads).
//!
//! Start at `apply`: the catalog text of a list of lifted edits, or at `candidate` for one row the
//! caller lifted itself.

use std::ops::Range;

use sha2::{Digest as _, Sha256};
use toml_edit::{
    Array, Document, DocumentMut, Item, RawString, Table, TableLike, TomlError, Value,
};

use crate::backend_kind::engine::EngineSpec;
use crate::config::text::{model_rows, restore_framing, survives_a_render};
use crate::config::{Config, ConfigError, ModelConfig, Profile, parse_config};
use crate::config_edit::ConfigEditError;
use crate::launch::knobs::{PrecedenceNote, RowKeys};
use crate::launch::lift::{
    KnobEdit as LiftEdit, LiftError, LiftResult, ProfileWrite, edit_of, field_names, lift, unset,
};

mod raw_args;
mod text_key;

pub(crate) use raw_args::{with_args, with_args_kept};
pub(crate) use text_key::{with_text_key, without_text_key};

/// The words a cell of the profile reads that the catalog writes another way, as the field, the
/// word in the catalog and the cell's word: the flag that keeps the experts of every layer in
/// system memory is `on` to the cell and `"all"` in the file.
const CATALOG_WORDS: &[(&str, &str, &str)] = &[("placement.moe_experts_in_ram", "all", "on")];

/// The word a cell reads for the `word` the catalog writes in `field`.
pub(crate) fn cell_word<'a>(field: &str, word: &'a str) -> &'a str {
    CATALOG_WORDS
        .iter()
        .find(|(name, written, _)| *name == field && *written == word)
        .map_or(word, |(_, _, cell)| cell)
}

/// The word the catalog writes in `field` for the `word` a cell reads.
fn catalog_word<'a>(field: &str, word: &'a str) -> &'a str {
    CATALOG_WORDS
        .iter()
        .find(|(name, _, cell)| *name == field && *cell == word)
        .map_or(word, |(_, written, _)| written)
}

/// Why the text of the catalog could not be edited. Nothing is written for any of them.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RewriteError {
    #[error("parse the catalog: {0}")]
    Parse(#[source] Box<TomlError>),
    /// The file renders differently from how it is written, so inserting a key would change other
    /// bytes too.
    #[error(
        "the catalog cannot be rewritten byte for byte (mixed line endings are the usual cause; make them uniform first); nothing was changed"
    )]
    Unreproducible,
    #[error("model {model} must occur exactly once in the catalog")]
    ModelNotUnique { model: String },
    #[error("the `{key}` of model {model} is not {shape}")]
    WrongShape {
        model: String,
        key: &'static str,
        shape: &'static str,
    },
    /// A profile key holds a value where the edit needs a table.
    #[error(
        "the profile of model {model} states `{field}` in a form that cannot take the edit; edit the file"
    )]
    FieldInTheWay { model: String, field: &'static str },
    /// The text was written, and the row it parses to is not the row the edit made.
    #[error(
        "model {model}: the rewritten catalog does not read back as the edit made it; nothing was changed"
    )]
    NotReproduced { model: String },
    /// The text was written, and no catalog parses it at all.
    #[error("the rewritten catalog does not parse: {source}")]
    Reload {
        #[source]
        /// The catalog reader's own error.
        source: ConfigError,
    },
}

impl From<TomlError> for RewriteError {
    fn from(error: TomlError) -> Self {
        Self::Parse(Box::new(error))
    }
}

/// How the words `on`, `off`, `true` and `false` are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Spelling {
    /// As the strings they are.
    Plain,
    /// As TOML booleans, for a field that holds a switch.
    Switch,
}

impl Spelling {
    pub(super) const ALL: [Self; 2] = [Self::Plain, Self::Switch];

    /// Whether this spelling writes any of `writes` otherwise than the plain one does.
    pub(super) fn matters(self, writes: &[ProfileWrite]) -> bool {
        self == Self::Plain
            || writes
                .iter()
                .flat_map(|write| &write.words)
                .any(|word| switch(word).is_some())
    }
}

/// What `word` says when it is a switch.
fn switch(word: &str) -> Option<bool> {
    match word {
        "on" | "true" => Some(true),
        "off" | "false" => Some(false),
        _ => None,
    }
}

/// What the edit does to the row of `model`.
pub(super) struct RowEdit<'a> {
    pub(super) model: &'a str,
    /// The row's `args` once the lifted tokens are gone: a subsequence of what they are.
    pub(super) args: &'a [String],
    /// The row's `context` key leaves: the profile states the figure now.
    pub(super) drop_context: bool,
    pub(super) writes: &'a [ProfileWrite],
    pub(super) spelling: Spelling,
}

/// The catalog `original` with `edit` applied to its row and nothing else changed.
pub(super) fn rewrite(original: &str, edit: &RowEdit<'_>) -> Result<String, RewriteError> {
    if let Some(text) = splice(original, edit)? {
        return Ok(text);
    }
    if !survives_a_render(original)? {
        return Err(RewriteError::Unreproducible);
    }
    let mut document = original.parse::<DocumentMut>()?;
    let row = row_mut(&mut document, edit.model)?;
    set_args(row, edit)?;
    if edit.drop_context {
        row.remove("context");
    }
    write_profile(row, edit)?;
    Ok(restore_framing(original, &document.to_string()))
}

/// The catalog `original` with a lifted row applied, in the spelling that reads back: the row's
/// `args` as the lift left them, the profile fields it wrote, and the row's `context` key when the
/// profile states that figure now. Nothing is written for any refusal. A word that may be a switch
/// is first written as text, and as a boolean when that does not read back; the refusal of the
/// first try is the one reported.
pub(crate) fn candidate(
    original: &str,
    row: &ModelConfig,
    lifted: &ModelConfig,
    writes: &[ProfileWrite],
    drop_context: bool,
) -> Result<String, RewriteError> {
    let mut refusal = None;
    for spelling in Spelling::ALL {
        if !spelling.matters(writes) {
            continue;
        }
        let edit = RowEdit {
            model: &row.key,
            args: &lifted.args,
            drop_context,
            writes,
            spelling,
        };
        let text = rewrite(original, &edit)?;
        match reads_back(&text, row, lifted) {
            Ok(()) => return Ok(text),
            Err(error) => {
                refusal.get_or_insert(error);
            }
        }
    }
    Err(refusal.unwrap_or(RewriteError::NotReproduced {
        model: row.key.clone(),
    }))
}

/// Whether the row `text` states for `row` is the row the lift made.
fn reads_back(text: &str, row: &ModelConfig, lifted: &ModelConfig) -> Result<(), RewriteError> {
    let reread = parse_config(text).map_err(|source| RewriteError::Reload { source })?;
    let same = reread
        .models
        .iter()
        .find(|read| read.key == row.key)
        .is_some_and(|read| same_row(read, lifted));
    if same {
        Ok(())
    } else {
        Err(RewriteError::NotReproduced {
            model: row.key.clone(),
        })
    }
}

/// Whether two rows are the same, a profile with nothing in it counting as none.
fn same_row(read: &ModelConfig, made: &ModelConfig) -> bool {
    let plain = |row: &ModelConfig| ModelConfig {
        profile: row
            .profile
            .clone()
            .filter(|profile| *profile != Profile::default()),
        ..row.clone()
    };
    plain(read) == plain(made)
}

/// The text with the values of the edit replaced where they stand, when that is all the edit is:
/// the arguments stay as they are, the `context` key stays, and every field to write is a number
/// or a string the file already states. `None` for any other edit.
fn splice(original: &str, edit: &RowEdit<'_>) -> Result<Option<String>, RewriteError> {
    // A field that leaves the row is never a replacement of a value where it stands.
    if edit.drop_context
        || edit.writes.is_empty()
        || edit.writes.iter().any(|write| write.words.is_empty())
    {
        return Ok(None);
    }
    let document = Document::parse(original)?;
    let mut rows = model_rows(&*document);
    rows.retain(|row| row.get("key").and_then(Item::as_str) == Some(edit.model));
    let [row] = rows.as_slice() else {
        return Err(RewriteError::ModelNotUnique {
            model: edit.model.to_owned(),
        });
    };
    let args: Vec<&str> = row
        .get("args")
        .and_then(Item::as_array)
        .map_or_else(Vec::new, |array| {
            array.iter().filter_map(Value::as_str).collect()
        });
    let profile = row.get("profile").and_then(Item::as_table_like);
    let replaced = profile.and_then(|profile| replacements(profile, edit, original));
    let unchanged =
        args.len() == edit.args.len() && args.iter().zip(edit.args).all(|(a, b)| a == b);
    let (true, Some(mut replaced)) = (unchanged, replaced) else {
        return Ok(None);
    };
    // From the end of the text to the start, so that a replacement does not move the next one.
    replaced.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut text = original.to_owned();
    for (span, value) in replaced {
        text.replace_range(span, &value);
    }
    Ok(Some(text))
}

/// Where each field of `writes` stands in `original` and what replaces it: the fields whose value
/// differs. `None` when a field is not a number or a string the profile already states (it is
/// missing, a list, a table) or two replacements would meet.
fn replacements(
    profile: &dyn TableLike,
    edit: &RowEdit<'_>,
    original: &str,
) -> Option<Vec<(Range<usize>, String)>> {
    let mut replaced: Vec<(Range<usize>, String)> = Vec::new();
    for write in edit.writes {
        let existing = stated(profile, write.field)?;
        let words = catalog_words(write);
        if item_words(existing).as_ref() == Some(&words) {
            continue;
        }
        let scalar = matches!(
            existing.as_value(),
            Some(Value::String(_) | Value::Integer(_))
        );
        let span = existing.span().filter(|_| scalar && !write.list)?;
        let value = spelled(original.get(span.clone())?, words.first()?, edit.spelling);
        let meets =
            |(other, _): &(Range<usize>, String)| other.start < span.end && span.start < other.end;
        if replaced.iter().any(meets) {
            return None;
        }
        replaced.push((span, value));
    }
    Some(replaced)
}

/// What the profile states for `field` (`sampling.temperature`, `slots`), if anything.
fn stated<'a>(profile: &'a dyn TableLike, field: &str) -> Option<&'a Item> {
    match field.split_once('.') {
        None => profile.get(field),
        Some((section, leaf)) => profile.get(section)?.as_table_like()?.get(leaf),
    }
}

/// The words of `write` as the catalog writes them.
fn catalog_words(write: &ProfileWrite) -> Vec<String> {
    write
        .words
        .iter()
        .map(|word| catalog_word(write.field, word).to_owned())
        .collect()
}

/// `word` as a value that stands where `old` stood: a whole number as digits, else a string in the
/// quotes `old` used (a literal one stays literal when the word allows it).
fn spelled(old: &str, word: &str, spelling: Spelling) -> String {
    let value = written(&[word.to_owned()], false, spelling);
    let literal = old.starts_with('\'') && !word.contains(['\'', '\n', '\r']);
    match value {
        Value::String(_) if literal => format!("'{word}'"),
        value => value.to_string(),
    }
}

/// The one row whose `key` is `model`, whether `models` is an array of tables or an inline array.
fn row_mut<'a>(
    document: &'a mut DocumentMut,
    model: &str,
) -> Result<&'a mut dyn TableLike, RewriteError> {
    let mut rows: Vec<&mut dyn TableLike> = match document.get_mut("models") {
        Some(Item::ArrayOfTables(rows)) => rows
            .iter_mut()
            .map(|row| row as &mut dyn TableLike)
            .collect(),
        Some(Item::Value(Value::Array(rows))) => rows
            .iter_mut()
            .filter_map(Value::as_inline_table_mut)
            .map(|row| row as &mut dyn TableLike)
            .collect(),
        _ => Vec::new(),
    };
    rows.retain(|row| row.get("key").and_then(Item::as_str) == Some(model));
    match (rows.pop(), rows.is_empty()) {
        (Some(row), true) => Ok(row),
        _ => Err(RewriteError::ModelNotUnique {
            model: model.to_owned(),
        }),
    }
}

fn set_args(row: &mut dyn TableLike, edit: &RowEdit<'_>) -> Result<(), RewriteError> {
    let array = row
        .get_mut("args")
        .and_then(Item::as_array_mut)
        .ok_or_else(|| RewriteError::WrongShape {
            model: edit.model.to_owned(),
            key: "args",
            shape: "a list",
        })?;
    let old: Vec<&str> = array.iter().filter_map(Value::as_str).collect();
    let stays = stays(&old, edit.args);
    let mut at = 0;
    for kept in stays {
        if kept {
            at += 1;
        } else {
            remove_item(array, at);
        }
    }
    Ok(())
}

/// For each of `old`, whether it stays: the first match of each of `new` in order. A `new` that is
/// not a subsequence of `old` leaves the tail unmatched, which the caller's read-back catches.
fn stays(old: &[&str], new: &[String]) -> Vec<bool> {
    let mut wanted = new.iter().peekable();
    old.iter()
        .map(|token| wanted.next_if(|next| next.as_str() == *token).is_some())
        .collect()
}

/// The text of a piece of decoration around an array item, empty when it has none.
fn decor_text(decor: Option<&RawString>) -> String {
    decor
        .and_then(RawString::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// What stood around the item that is taken out: the text before it (after the previous comma or
/// the bracket, comments included), the text after it up to its comma, and whether it stood right
/// behind the opening bracket.
struct Removed {
    prefix: String,
    suffix: String,
    first: bool,
}

/// What comes after the removed item, as the text that stood in front of it.
enum Following {
    /// The next item, and what stood before it.
    Item(String),
    /// The closing bracket, and what stood before it (the list's trailing text).
    End(String),
}

impl Following {
    fn text(&self) -> &str {
        match self {
            Self::Item(text) | Self::End(text) => text,
        }
    }
}

/// Takes the item at `at` out of `array`. The item's tokens and its comma go; so does its line when
/// nothing else is on it. Every comment stays where it was read, and so does the line structure
/// of everything around the item: what follows takes over the text that stood before the item
/// (or after it) so that no kept item moves to another line.
fn remove_item(array: &mut Array, at: usize) {
    let Some(item) = array.get(at) else {
        return;
    };
    let removed = Removed {
        prefix: decor_text(item.decor().prefix()),
        suffix: decor_text(item.decor().suffix()),
        first: at == 0,
    };
    array.remove(at);
    let following = match array.get(at) {
        Some(next) => Following::Item(decor_text(next.decor().prefix())),
        None => Following::End(array.trailing().as_str().unwrap_or_default().to_owned()),
    };
    let text = text_in_place(&removed, &following);
    match array.get_mut(at) {
        Some(next) => next.decor_mut().set_prefix(text),
        None => array.set_trailing(text),
    }
}

/// The text that replaces `removed` in front of what follows it: the prefix of the next item, or
/// the end of the list.
fn text_in_place(removed: &Removed, following: &Following) -> String {
    let after = following.text();
    let on_line_before = !removed.first && !removed.prefix.contains('\n');
    let on_line_after = matches!(following, Following::Item(_))
        && !removed.suffix.contains('\n')
        && !after.contains('\n');
    let closing = format!("{}{after}", removed.suffix);
    match (on_line_before, on_line_after) {
        // Between two items of a line: the next one stays behind the previous one.
        (true, true) => after.to_owned(),
        // First on its line, with the next one on it: the next one takes its place.
        (false, true) => removed.prefix.clone(),
        // Last on a line that goes on before it: whatever ended the line (a comment) still ends it.
        (true, false) => closing,
        (false, false) => line_goes(&removed.prefix, &closing),
    }
}

/// The text left of a line that held nothing but the removed item: the lines above it, a comment
/// that stood beside it on a line of its own at its indentation, and what came after the line.
fn line_goes(prefix: &str, closing: &str) -> String {
    let (head, rest) = closing.split_once('\n').unwrap_or((closing, ""));
    let comment = Some(head.trim()).filter(|text| text.starts_with('#'));
    let Some(newline) = prefix.rfind('\n') else {
        // It stood on the line of the opening bracket: nothing to take out but the item.
        return comment.map_or_else(
            || closing.to_owned(),
            |comment| format!("{prefix}{comment}\n{rest}"),
        );
    };
    let (above, indent) = prefix.split_at(newline + 1);
    let line = comment.map_or_else(String::new, |comment| format!("{indent}{comment}\n"));
    format!("{above}{line}{rest}")
}

fn write_profile(row: &mut dyn TableLike, edit: &RowEdit<'_>) -> Result<(), RewriteError> {
    if edit.writes.is_empty() {
        return Ok(());
    }
    // Fields that leave a row that has no profile have nothing to leave.
    if !row.contains_key("profile") && edit.writes.iter().all(|write| write.words.is_empty()) {
        return Ok(());
    }
    if !row.contains_key("profile") {
        let mut table = new_table();
        table.set_implicit(true);
        row.insert("profile", Item::Table(table));
    }
    let profile = row
        .get_mut("profile")
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| RewriteError::WrongShape {
            model: edit.model.to_owned(),
            key: "profile",
            shape: "a table",
        })?;
    for write in edit.writes {
        put(profile, write, edit)?;
    }
    // A profile every field of which left goes with them.
    if profile.is_empty() {
        row.remove("profile");
    }
    Ok(())
}

/// A table that starts its own paragraph.
fn new_table() -> Table {
    let mut table = Table::new();
    table.decor_mut().set_prefix("\n");
    table
}

/// Sets the profile field `write.field`: a key of the profile, or of one of its tables.
fn put(
    profile: &mut dyn TableLike,
    write: &ProfileWrite,
    edit: &RowEdit<'_>,
) -> Result<(), RewriteError> {
    let (section, leaf) = match write.field.split_once('.') {
        Some((section, leaf)) => (Some(section), leaf),
        None => (None, write.field),
    };
    if write.words.is_empty() {
        take_out(profile, section, leaf);
        return Ok(());
    }
    let table = match section {
        None => profile,
        Some(section) => section_mut(profile, section, write, edit.model)?,
    };
    set_value(table, leaf, write, edit.spelling);
    Ok(())
}

/// Takes the key `leaf` out of the profile or of its table `section`, and the table with it when
/// that leaves it without a key. A key that is not there is no change. The comment that stood above
/// the key goes with it: it described what is no longer there.
fn take_out(profile: &mut dyn TableLike, section: Option<&str>, leaf: &str) {
    let Some(section) = section else {
        profile.remove(leaf);
        return;
    };
    let Some(table) = profile.get_mut(section).and_then(Item::as_table_like_mut) else {
        return;
    };
    table.remove(leaf);
    if table.is_empty() {
        profile.remove(section);
    }
}

/// The table `section` of the profile, made if it is not there. The KV type is the one section
/// that may be a plain string (both sides alike); it becomes a table with both sides, which is
/// what a profile that sets one side holds.
fn section_mut<'a>(
    profile: &'a mut dyn TableLike,
    section: &str,
    write: &ProfileWrite,
    model: &str,
) -> Result<&'a mut dyn TableLike, RewriteError> {
    let both = profile
        .get(section)
        .and_then(Item::as_str)
        .filter(|_| section == "kv")
        .map(str::to_owned);
    if let Some(kind) = both {
        let mut table = new_table();
        table.insert("k", Item::Value(Value::from(kind.clone())));
        table.insert("v", Item::Value(Value::from(kind)));
        profile.insert(section, Item::Table(table));
    } else if !profile.contains_key(section) {
        profile.insert(section, Item::Table(new_table()));
    }
    profile
        .get_mut(section)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| RewriteError::FieldInTheWay {
            model: model.to_owned(),
            field: write.field,
        })
}

/// Sets `leaf` of `table` to what `write` says, unless it says that already. The value keeps the
/// spacing and the comment of the one it replaces.
fn set_value(table: &mut dyn TableLike, leaf: &str, write: &ProfileWrite, spelling: Spelling) {
    let words = catalog_words(write);
    let value = written(&words, write.list, spelling);
    match table.get_mut(leaf) {
        Some(item) if item_words(item).as_ref() == Some(&words) => {}
        Some(item) => {
            let decor = item.as_value().map(|old| old.decor().clone());
            let mut value = value;
            if let Some(decor) = decor {
                *value.decor_mut() = decor;
            }
            *item = Item::Value(value);
        }
        None => {
            table.insert(leaf, Item::Value(value));
        }
    }
}

/// The TOML value for `words`: a list of strings, or the one word as a number when it is a whole
/// number as written and as a string otherwise.
fn written(words: &[String], list: bool, spelling: Spelling) -> Value {
    if list {
        return Value::Array(
            words
                .iter()
                .map(|word| Value::from(word.as_str()))
                .collect(),
        );
    }
    let word = words.first().map_or("", String::as_str);
    if let Some(on) = switch(word).filter(|_| spelling == Spelling::Switch) {
        return Value::from(on);
    }
    match word.parse::<i64>() {
        Ok(number) if number.to_string() == word => Value::from(number),
        _ => Value::from(word),
    }
}

/// The words a value of the profile holds, as text.
fn item_words(item: &Item) -> Option<Vec<String>> {
    fn word(value: &Value) -> Option<String> {
        match value {
            Value::String(text) => Some(text.value().clone()),
            Value::Integer(number) => Some(number.value().to_string()),
            Value::Boolean(on) => Some(if *on.value() { "on" } else { "off" }.to_owned()),
            _ => None,
        }
    }
    match item.as_value()? {
        Value::Array(items) => items.iter().map(word).collect(),
        single => word(single).map(|word| vec![word]),
    }
}

// ---- the shared edit path -------------------------------------------------------------------

/// One knob of the typed profile the caller wants to change: the field as the catalog names it
/// (`sampling.temperature`, `context_per_slot`, `placement.gpu_layers`) and the word for its
/// value, as the catalog writes it. The one pair of the three doors: the window stages it
/// (`desktop::preview::KnobEdit`), the product action carries it (`ProfileKnobEdit`), and the lift
/// takes it; both public names are this type.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KnobEdit {
    /// The field of the typed profile.
    pub field: String,
    /// The value to set, in the catalog's words.
    pub value: String,
}

impl KnobEdit {
    /// The edit that sets `field` to `value`.
    pub fn new(field: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            value: value.into(),
        }
    }
}

/// Why a list of typed edits could not be applied to a catalog text. Nothing is written for any
/// of them; the caller keeps its file.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ProfileEditError {
    #[error("parse the catalog: {0}")]
    Parse(#[source] Box<TomlError>),
    /// The file has no `schema` key: it is the v1 form, and an edit that writes a typed profile
    /// into it would leave a file the loader refuses. The migration converts it; this never does.
    #[error("the catalog is schema v1; run `ib migrate`; nothing was changed")]
    NeedsMigration,
    #[error("model {model} is not in the catalog")]
    ModelNotRegistered { model: String },
    #[error("model {model} has no field `{field}`; the fields of {engine} are: {known}")]
    UnknownField {
        model: String,
        field: String,
        engine: &'static str,
        known: String,
    },
    #[error("model {model}: {source}")]
    Lift {
        model: String,
        #[source]
        source: LiftError,
    },
    #[error("the catalog cannot be rewritten to show this edit: {source}")]
    Text {
        #[source]
        source: RewriteError,
    },
    /// The catalog as the file states it does not load: the version refusal (`schema = 1`), a
    /// strict-parse failure, anything the loader says.
    #[error("the catalog does not load: {0}")]
    Config(#[source] ConfigError),
}

/// What the edits made of the row: the lift's account, and the row with the lift written into it.
pub(crate) struct Lifted {
    /// The lift's account: what left `args`, the profile fields it wrote, the context it moved.
    pub(crate) result: LiftResult,
    /// The row with the lift written into it, as the CLI's `--write` would put it in the file.
    pub(crate) row: ModelConfig,
}

/// The edits applied in order, each on the row as the last left it, on the file's own values. The
/// profile and the arguments carry over from one edit to the next, as they do in `ib profile set`.
pub(crate) fn lift_all(
    spec: &EngineSpec,
    file: &ModelConfig,
    edits: &[KnobEdit],
) -> Result<Lifted, ProfileEditError> {
    lift_all_with(spec, file, &[], edits)
}

/// [`lift_all`] after the fields named in `unset` have left the row: their raw occurrences go out
/// of `args` and their place in the profile is cleared (`launch::lift::unset`), each on the row as
/// the last left it, and then the edits are applied. A field the row does not state is no change; a
/// field the engine does not declare, or one a catalog key states (the memory), is refused as an
/// unknown field is.
pub(crate) fn lift_all_with(
    spec: &EngineSpec,
    file: &ModelConfig,
    unset_fields: &[String],
    edits: &[KnobEdit],
) -> Result<Lifted, ProfileEditError> {
    let mut profile = file.profile.clone().unwrap_or_default();
    let mut args = file.args.clone();
    let mut context = file.context;
    let mut carried = LiftResult {
        args: file.args.clone(),
        lifted: Vec::new(),
        context: None,
        notes: Vec::new(),
        writes: Vec::new(),
    };
    for field in unset_fields {
        let one = unset(spec, &args, &mut profile, field).ok_or_else(|| {
            ProfileEditError::UnknownField {
                model: file.key.clone(),
                field: field.clone(),
                engine: file.backend_kind().as_str(),
                known: known_fields(spec),
            }
        })?;
        args.clone_from(&one.args);
        carried = carry(carried, one, &args);
    }
    for edit in edits {
        let named = lift_edit(spec, file, edit)?;
        let keys = RowKeys {
            context: Some(context),
            ..RowKeys::default()
        };
        let one = lift(spec, &args, &mut profile, &named, &keys).map_err(|source| {
            ProfileEditError::Lift {
                model: file.key.clone(),
                source,
            }
        })?;
        context = one.context.unwrap_or(context);
        args = one.args.clone();
        carried = carry(carried, one, &args);
    }
    let row = carried.edited_row(file, &profile);
    Ok(Lifted {
        result: carried,
        row,
    })
}

/// The second lift applied after the first: the arguments it left, and the union of what the two
/// moved. A field written twice keeps the last words, which is what the file will state.
fn carry(mut into: LiftResult, from: LiftResult, args: &[String]) -> LiftResult {
    into.args = args.to_vec();
    into.lifted.extend(from.lifted);
    into.context = from.context.or(into.context);
    into.notes.extend(from.notes);
    for write in from.writes {
        match into.writes.iter_mut().find(|old| old.field == write.field) {
            Some(old) => *old = write,
            None => into.writes.push(write),
        }
    }
    into
}

/// The edit as the lift names it: the field, with the word the cell reads for the word the catalog
/// writes. An unknown field names the engine's fields, as `ib profile set` does.
fn lift_edit(
    spec: &EngineSpec,
    file: &ModelConfig,
    edit: &KnobEdit,
) -> Result<LiftEdit, ProfileEditError> {
    let word = cell_word(&edit.field, &edit.value);
    edit_of(spec, &edit.field, word).ok_or_else(|| ProfileEditError::UnknownField {
        model: file.key.clone(),
        field: edit.field.clone(),
        engine: file.backend_kind().as_str(),
        known: known_fields(spec),
    })
}

/// The engine's declaration of a field, for the messages that name what an engine has.
fn known_fields(spec: &EngineSpec) -> String {
    field_names(spec).join(", ")
}

/// The catalog text with a lifted row applied, in the spelling that reads back. Nothing is written
/// to disk: the text is only what the caller validates, shows, or writes.
pub(crate) fn candidate_text(
    original: &str,
    file: &ModelConfig,
    lifted: &Lifted,
) -> Result<String, ProfileEditError> {
    candidate(
        original,
        file,
        &lifted.row,
        &lifted.result.writes,
        lifted.result.context.is_some(),
    )
    .map_err(|source| ProfileEditError::Text { source })
}

/// What `apply` made of a catalog: the text with the edits in it, the argument occurrences the
/// lift moved out of the row, and what it has to say about the precedence of the two forms. A
/// caller that must know whether anything changed compares the text with what it gave.
pub(crate) struct Applied {
    /// The catalog text with the lifted edits written into it.
    pub(crate) text: String,
    /// What left `args`, one entry per occurrence as it was written (the preview's `lift_required`).
    pub(crate) lifted: Vec<String>,
    /// Where a raw argument outranked the typed value it was lifted into.
    pub(crate) notes: Vec<PrecedenceNote>,
}

/// The catalog `text` with the typed edits `edits` applied to the row `model_key`, through the
/// same lift the preview shows: the arguments that state a field move into the profile, the field
/// takes the value, and every other byte of the file stays. The row is found by its key, as the
/// file states it: an alias or a file name names no row here. A file without `schema` is the v1
/// form and is refused with [`ProfileEditError::NeedsMigration`]; a file that would not load is
/// refused by the loader's own words. An empty list of edits is the text as it is. Nothing is
/// written for any refusal.
pub(crate) fn apply(
    text: &str,
    model_key: &str,
    edits: &[KnobEdit],
) -> Result<Applied, ProfileEditError> {
    let not_registered = || ProfileEditError::ModelNotRegistered {
        model: model_key.to_owned(),
    };
    if text.trim().is_empty() {
        return Err(not_registered());
    }
    require_schema_2(text)?;
    let config = parse_config(text).map_err(ProfileEditError::Config)?;
    let file = config
        .models
        .iter()
        .find(|row| row.key == model_key)
        .ok_or_else(not_registered)?;
    if edits.is_empty() {
        return Ok(Applied {
            text: text.to_owned(),
            lifted: Vec::new(),
            notes: Vec::new(),
        });
    }
    let lifted = lift_all(file.backend_kind().spec(), file, edits)?;
    let edited = candidate_text(text, file, &lifted)?;
    Ok(Applied {
        text: edited,
        lifted: lifted.result.lifted,
        notes: lifted.result.notes,
    })
}

/// A file without `schema` is the v1 form, which the typed profile needs the migration to leave.
pub(crate) fn require_schema_2(text: &str) -> Result<(), ProfileEditError> {
    let document =
        Document::parse(text).map_err(|error| ProfileEditError::Parse(Box::new(error)))?;
    if document.contains_key("schema") {
        return Ok(());
    }
    Err(ProfileEditError::NeedsMigration)
}

/// Refuses an edit that changes the file and nothing the daemon runs: a row that another layer
/// (the user catalog) defines wins over the catalog being edited, as a whole. `before` and `after`
/// are the catalog as the daemon loads it with the file as it is and with the edit written, and
/// the row `key` must launch differently in them (its arguments, its profile, its context).
pub(crate) fn require_effect(
    before: &Config,
    after: &Config,
    key: &str,
) -> Result<(), ConfigEditError> {
    let launches = |config: &Config| {
        config
            .models
            .iter()
            .find(|row| row.key == key)
            .map(|row| (row.args.clone(), row.profile.clone(), row.context))
    };
    if launches(before) == launches(after) {
        return Err(ConfigEditError::RowShadowed {
            model: key.to_owned(),
        });
    }
    Ok(())
}

/// The name of a catalog text: the SHA-256 of its bytes in lowercase hex. A preview names the text
/// it was made from, and a writer that was told that name refuses a file that is not that text any
/// more.
pub(crate) fn catalog_revision(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

#[cfg(test)]
mod raw_args_tests;
#[cfg(test)]
mod rewrite_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod text_key_tests;
#[cfg(test)]
mod unset_tests;
