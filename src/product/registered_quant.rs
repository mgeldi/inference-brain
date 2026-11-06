//! The quantisation of a model row that is registered from a file, read from the file.
//!
//! A GGUF carries its quantisation in the header (`general.file_type`, named by
//! `model_file::quant`), so a row made from a file the person chose, or from a download that
//! has just been placed, says `Q5_K_M` and not `unspecified`. A `quant` the draft already states
//! stands: the person or the caller knows what they meant. A file that is no GGUF, cannot be read,
//! or states a type the table does not name leaves the draft as it is, so the catalog's default
//! (`unspecified`) applies and nothing is invented.
//!
//! Start at [`with_file_quant`]; the registration of a file (`ProductService`) and the add of a
//! finished download (`service::hf::register`) both call it.

use super::types::ModelDraft;
use crate::model_file::quant;
use serde_json::{Map, Value};

/// `draft`, with the `quant` its artifact's GGUF header states when the draft states none.
pub(crate) fn with_file_quant(mut draft: ModelDraft) -> ModelDraft {
    let mut fields = match std::mem::take(&mut draft.fields) {
        Value::Object(fields) => fields,
        Value::Null => Map::new(),
        other => {
            draft.fields = other;
            return draft;
        }
    };
    if !states_a_quant(&fields)
        && let Some(name) = quant::of_file(&draft.artifact)
    {
        fields.insert("quant".to_owned(), Value::String(name.to_owned()));
    }
    draft.fields = Value::Object(fields);
    draft
}

/// Whether `fields` already carry a quant a person or a caller chose: a word that is not empty
/// and not the catalog's `unspecified`.
fn states_a_quant(fields: &Map<String, Value>) -> bool {
    fields
        .get("quant")
        .and_then(Value::as_str)
        .is_some_and(|word| {
            let word = word.trim();
            !word.is_empty() && !word.eq_ignore_ascii_case("unspecified")
        })
}
