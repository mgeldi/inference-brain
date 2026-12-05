//! The `reasoning` capability of a model row that is registered from a file, read from the file.
//!
//! Downloaded and local GGUFs share one registration rule. The chat template states whether
//! the row can reason. Qwen4's tokenizer and decoder layout identify its sampling defaults even
//! for community conversions whose file and repository names differ from the original release.
//! A supplied min-p, sampling preset or capability list is preserved.

use super::types::ModelDraft;
use crate::model_file::chat_template;
use serde_json::{Map, Value};

/// The capability word of a model that thinks, as the catalog states it in `capabilities`.
const REASONING: &str = "reasoning";

/// Add the defaults its file supports, including Qwen's min-p when a Qwen4 GGUF and its
/// caller leave this threshold unspecified. File and repository names can be chosen freely.
pub(crate) fn with_file_defaults(mut draft: ModelDraft) -> Result<ModelDraft, super::ProductError> {
    let Some(facts) = chat_template::metadata_of(&draft.artifact) else {
        return Ok(draft);
    };
    if facts.adapter_only {
        return Err(super::file_fault::refusal(
            draft.artifact,
            crate::model_file::soundness::FileFault::AdapterOnly,
        ));
    }
    let qwen_sampler = draft.backend == "llama-cpp" && facts.is_qwen4_35b_a3b() && !facts.has_min_p;
    let thinks = facts.thinks() == Some(true);
    if !qwen_sampler && !thinks {
        return Ok(draft);
    }
    let mut fields = match std::mem::take(&mut draft.fields) {
        Value::Object(fields) => fields,
        Value::Null => Map::new(),
        other => {
            draft.fields = other;
            return Ok(draft);
        }
    };
    if thinks && let Some(capabilities) = with_word(fields.get("capabilities")) {
        fields.insert("capabilities".to_owned(), capabilities);
    }
    if qwen_sampler {
        qwen_min_p(&mut fields);
    }
    draft.fields = Value::Object(fields);
    Ok(draft)
}

/// Respect GGUF sampler metadata (checked by the caller), typed profiles and raw row flags.
fn qwen_min_p(fields: &mut Map<String, Value>) {
    let sampling = fields
        .get("profile")
        .and_then(|profile| profile.get("sampling"));
    if sampling.is_some_and(|s| s.get("min_p").is_some() || s.get("preset").is_some()) {
        return;
    }
    let Some(args) = fields
        .entry("args")
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
    else {
        return;
    };
    if !args
        .iter()
        .filter_map(Value::as_str)
        .any(|arg| crate::launch::argv::matches_option(arg, "--min-p"))
    {
        args.extend([Value::from("--min-p"), Value::from("0")]);
    }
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
