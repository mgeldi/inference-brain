//! Whether a model row can be started by its engine as it is set up, asked where a model is added
//! (`ProductAction::RegisterModel`, which refuses it) and of every card of the catalog summary (whose
//! `file_fault` then names the code, so the window shows the card with its reason and a way out
//! instead of an unjudged "Load"). Two faults, each the start's own rule:
//!
//! - **`model_needs_preparing`**: the engine starts only from files prepared from the model
//!   (`BackendKind::prepared_row_flag`, Strata's `--pack`) and the row's arguments name none;
//! - **`member_missing`**: the model is a folder of an engine that names the files the folder must
//!   hold (an Edge0 folder), and one is missing (`ArtifactOption::validate_members`).

use crate::backend_kind::BackendKind;
use crate::product::ProductError;
use serde_json::Value;
use std::path::Path;

/// The refusal a start of the row would meet, `None` when neither rule speaks against it. `fields`
/// are the row's fields as JSON (its `args` among them), `artifact` its model file or folder.
pub(crate) fn setup_fault(
    backend: &str,
    fields: &Value,
    artifact: &Path,
    key: &str,
) -> Option<ProductError> {
    let kind = backend.parse::<BackendKind>().ok()?;
    unprepared(kind, fields).or_else(|| incomplete_folder(kind, artifact, key))
}

/// The code the window words a fault by.
pub(crate) fn code_of(fault: &ProductError) -> Option<String> {
    fault.job_result().and_then(|body| {
        body.get("error_code")
            .and_then(Value::as_str)
            .map(str::to_owned)
    })
}

fn unprepared(kind: BackendKind, fields: &Value) -> Option<ProductError> {
    let flag = kind.prepared_row_flag()?;
    let named = (fields.get("args"))
        .and_then(Value::as_array)
        .is_some_and(|args| args.iter().any(|arg| arg.as_str() == Some(flag)));
    (!named).then(|| ProductError::ModelNeedsPreparing {
        engine: match kind {
            BackendKind::Strata => "Strata".to_owned(),
            other => other.as_str().to_owned(),
        },
        flag,
    })
}

fn incomplete_folder(kind: BackendKind, artifact: &Path, key: &str) -> Option<ProductError> {
    // A folder that is not there is the availability's question, not this one's.
    artifact.is_dir().then_some(())?;
    let path = artifact.to_str()?;
    let spec = kind.capabilities().artifact_arguments;
    (spec.additional.iter())
        .filter(|option| {
            !option.required_members.is_empty()
                && option
                    .names
                    .iter()
                    .any(|name| spec.model_options.contains(name))
        })
        .find_map(|option| option.validate_members(path, key).err())
        .map(|error| ProductError::ModelMemberMissing {
            message: error.to_string(),
        })
}

#[cfg(test)]
#[path = "setup_fault_tests.rs"]
mod tests;
