//! The images switch of a row, written into the catalog **text**: every byte the switch does not
//! change stays as the file has it — comments, the order of the keys, spacing, quotes and line
//! endings — so a row a person wrote by hand is switched in place.
//!
//! `vision::edit_row` says what the row becomes; this module writes only the parts of it that
//! differ, each by the byte-preserving editor that owns it: the row's `args`
//! (`profile_edit::with_args_kept`, which takes a token out the way a lift does and appends a new
//! one, so a comment in the list stays), its `mmproj` key (`profile_edit::with_text_key`) and the
//! typed `vision.projector` (`profile_edit::apply`, the one door of typed profile edits, which
//! needs a catalog with `schema = 2`; an older one has the key taken out instead,
//! `profile_edit::without_text_key`). A file the render cannot reproduce byte for byte
//! is refused and nothing is written. Start at [`edit_text`].

use super::vision::{Change, Row, edit_row};
use crate::backend_kind::vision::VisionSwitch;
use crate::profile_edit::{
    self, KnobEdit, ProfileEditError, with_args_kept, with_text_key, without_text_key,
};

/// The typed field that turns a projector on or off.
const TYPED_FIELD: &str = "vision.projector";

/// What the switch is asked to do to a row: the engine's way, the change, and the reserve a
/// switched-on Strata row states.
pub(crate) struct Edit<'a> {
    pub(crate) switch: VisionSwitch,
    pub(crate) change: &'a Change,
    pub(crate) reserve_mib: u64,
}

/// `text` with the row `key`, which is `before` in it, switched as `edit` asks; `None` when it
/// already is as asked and nothing is to be written.
pub(crate) fn edit_text(
    text: &str,
    key: &str,
    before: &Row,
    edit: &Edit<'_>,
) -> Result<Option<String>, ProfileEditError> {
    let mut after = before.clone();
    let change = change_for(text, edit);
    if !edit_row(&mut after, edit.switch, change, edit.reserve_mib) {
        return Ok(None);
    }
    let text_error = |source| ProfileEditError::Text { source };
    let mut out = text.to_owned();
    if args_of(&after) != args_of(before) {
        out = with_args_kept(&out, key, &args_of(&after)).map_err(text_error)?;
    }
    if let Some(reader) = changed_text(before, &after, "mmproj") {
        out = with_text_key(&out, key, "mmproj", reader).map_err(text_error)?;
    } else if before.contains_key("mmproj") && !after.contains_key("mmproj") {
        out = without_text_key(&out, key, "mmproj").map_err(text_error)?;
    }
    if let Some(word) = typed_word(&after).filter(|word| typed_word(before) != Some(word)) {
        out = profile_edit::apply(&out, key, &[KnobEdit::new(TYPED_FIELD, word)])?.text;
    }
    Ok((out != text).then_some(out))
}

/// The change as the catalog `text` can hold it: the typed `off` of llama.cpp is a profile, which
/// only a catalog with `schema = 2` holds, so an older one gives up the reader's key instead.
fn change_for<'a>(text: &str, edit: &'a Edit<'_>) -> &'a Change {
    let projector_key = matches!(edit.switch, VisionSwitch::ProjectorKey { .. });
    if projector_key
        && matches!(edit.change, Change::Off)
        && profile_edit::require_schema_2(text).is_err()
    {
        return &Change::OffByKey;
    }
    edit.change
}

fn args_of(row: &Row) -> Vec<String> {
    row.get("args")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The text `key` has in `after` when it is not what it was in `before`.
fn changed_text<'a>(before: &'a Row, after: &'a Row, key: &str) -> Option<&'a str> {
    let text = |row: &'a Row| row.get(key).and_then(toml::Value::as_str);
    text(after).filter(|now| text(before) != Some(now))
}

/// The row's typed `vision.projector`, when it states one.
fn typed_word(row: &Row) -> Option<&str> {
    row.get("profile")?
        .get("vision")?
        .get("projector")?
        .as_str()
}
