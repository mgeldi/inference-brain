//! Whether a model row can be started by its engine as it is set up, asked where a model is added
//! (`ProductAction::RegisterModel`, which refuses it) and of every card of the catalog summary (whose
//! `file_fault` then names the code and `fault_detail` the rest, so the window shows the card with
//! its reason and a way out instead of an unjudged "Load"). Each fault is the add's own rule, so a
//! row an older build let through is judged as an add would judge it today:
//!
//! - **`model_needs_preparing`**: the engine starts only from files prepared from the model
//!   (`BackendKind::prepared_row_flag`, Strata's `--pack`) and the row's arguments name none;
//! - **`member_missing`**: the model is a folder of an engine that names the files the folder must
//!   hold (an Edge0 folder), and one is missing (`ArtifactOption::validate_members`), or the folder
//!   of an engine that reads only Hugging Face model folders lacks `config.json` or its weights
//!   (`folder_model::missing_weights_member`). The body names the file.
//!
//! Which models an engine can run is no question of this module: the installed engine answers it.

use crate::backend_kind::BackendKind;
use crate::backend_kind::artifacts::ArtifactError;
use crate::product::ProductError;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The refusal a start of the row would meet, `None` when no rule speaks against it. `fields`
/// are the row's fields as JSON (its `args` among them), `artifact` its model file or folder.
pub(crate) fn setup_fault(
    backend: &str,
    fields: &Value,
    artifact: &Path,
    key: &str,
) -> Option<ProductError> {
    let kind = backend.parse::<BackendKind>().ok()?;
    let unprepared = unprepared(kind, fields);
    if kind == BackendKind::Strata
        && unprepared.is_some()
        && crate::backends::strata_qwen4::local_pack(artifact)
    {
        let table = qwen4_table(artifact, fields);
        return (!table.is_file()).then(|| ProductError::ModelMemberMissing {
            message: format!(
                "The Qwen4 pack requires the lookup table {}",
                table.display()
            ),
            member: table
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
        });
    }
    unprepared
        .or_else(|| incomplete_folder(kind, artifact, key))
        .or_else(|| not_weights(kind, artifact))
}

/// The table selected when this pack was registered. A manual row may leave it to the adapter.
pub(crate) fn qwen4_table(pack: &Path, fields: &Value) -> PathBuf {
    let args = fields
        .get("args")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    crate::backends::strata_qwen4::table_from_args(pack, &args)
}

fn unprepared(kind: BackendKind, fields: &Value) -> Option<ProductError> {
    let shape_component = fields
        .get("args")
        .and_then(Value::as_array)
        .is_some_and(|args| {
            args.iter().any(|v| {
                matches!(
                    v.as_str(),
                    Some(
                        crate::backends::strata_inkling::FLAG
                            | crate::backends::strata_qwen4::GGUF_FLAG
                            | crate::backends::strata_glimmer::TOKENIZER
                            | crate::backends::strata_setup::RESULT
                    )
                )
            })
        });
    if kind == BackendKind::Strata && shape_component {
        return None;
    }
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
        .map(|error| {
            let member = match &error {
                ArtifactError::MissingMember { member, .. } => member
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned()),
                _ => None,
            };
            ProductError::ModelMemberMissing {
                message: error.to_string(),
                member,
            }
        })
}

/// The folder of an engine that reads only Hugging Face model folders (vLLM) that lacks
/// `config.json` or its weights: the add's refusal (`folder_model`), named by the missing file.
fn not_weights(kind: BackendKind, artifact: &Path) -> Option<ProductError> {
    (artifact.is_dir() && crate::product::folder_model::reads_only_weights(kind)).then_some(())?;
    let member = crate::product::folder_model::missing_weights_member(artifact)?;
    Some(ProductError::ModelMemberMissing {
        message: format!(
            "{} is no Hugging Face model folder: {member} is missing",
            artifact.display()
        ),
        member: Some(member.to_owned()),
    })
}
