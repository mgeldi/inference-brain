//! The `reasoning` capability of a model row that is registered from a file, read from the file.
//!
//! A model whose own chat template asks it to think is a model that has the capability the catalog
//! calls `reasoning`, and the row should say so for every reader of it — the desktop page's thinking
//! choice, the gateway, the roles — and not only for the page that reads the file again. A row made
//! from a file the person chose, or from a download that has just been placed, takes the word from
//! the template (`model_file::chat_template`); nothing is added on a guess.
//!
//! Start at [`with_file_reasoning`], the sibling of `registered_quant::with_file_quant`: a file that
//! is no GGUF, cannot be read, states no template, states one the reader will not keep, or states one
//! that speaks of no thinking leaves the draft as it is, so the catalog's default (no capabilities)
//! applies and nothing is invented. A capability the draft already states stands, and a list of a
//! shape this rule does not know is left to the catalog's validator.

use super::types::ModelDraft;
use crate::model_file::chat_template;
use serde_json::{Map, Value};

/// The capability word of a model that thinks, as the catalog states it in `capabilities`.
const REASONING: &str = "reasoning";

/// `draft`, with `reasoning` among the capabilities its artifact's chat template asks for.
pub(crate) fn with_file_reasoning(mut draft: ModelDraft) -> ModelDraft {
    if chat_template::thinks_in_file(&draft.artifact) != Some(true) {
        return draft;
    }
    let mut fields = match std::mem::take(&mut draft.fields) {
        Value::Object(fields) => fields,
        Value::Null => Map::new(),
        other => {
            draft.fields = other;
            return draft;
        }
    };
    if let Some(capabilities) = with_word(fields.get("capabilities")) {
        fields.insert("capabilities".to_owned(), capabilities);
    }
    draft.fields = Value::Object(fields);
    draft
}

/// The capability list with the word in it: a row that states none gets one, a list gains the word
/// when it lacks it, and a row whose `capabilities` is of a shape this rule does not know is left
/// alone (`None`), as the validator judges that row as it stands.
fn with_word(stated: Option<&Value>) -> Option<Value> {
    let word = Value::String(REASONING.to_owned());
    match stated {
        None => Some(Value::Array(vec![word])),
        Some(Value::Array(words)) => (!words.contains(&word)).then(|| {
            let mut both = words.clone();
            both.push(word);
            Value::Array(both)
        }),
        Some(_) => None,
    }
}
