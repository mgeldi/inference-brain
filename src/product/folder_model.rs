//! What model a folder a person picked holds: a Hugging Face model folder
//! (`config.json` beside `*.safetensors`), which the folder engines read, or one GGUF model file,
//! which the GGUF engines read as a file. The add of a folder reads the answer: a GGUF engine is
//! given the file inside, and a folder engine is refused with the file named, so a folder that
//! holds a GGUF never becomes a card of an engine that cannot read it.
//!
//! Start at [`folder_model`]. Only the folder's own entries are read, never a file's bytes. A GGUF
//! projector (`mmproj…`) is no model, and the shards of a split model count as one, by their first
//! shard (`…-00001-of-0000N.gguf`).

use crate::backend_kind::{BackendKind, ModelFormat};
use crate::model_file::gguf::named_gguf;
use crate::product::ProductError;
use crate::product::types::ModelDraft;
use std::path::{Path, PathBuf};

/// What a folder holds, as an add reads it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FolderModel {
    /// A Hugging Face model folder: `config.json` and at least one `*.safetensors` file.
    Weights,
    /// Exactly one GGUF model file (the first shard of a split one), and no Hugging Face weights.
    Gguf(PathBuf),
    /// Anything else: an empty folder, several GGUF models, a folder of another format.
    Other,
}

/// What the folder `dir` holds.
pub(crate) fn folder_model(dir: &Path) -> FolderModel {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return FolderModel::Other;
    };
    let files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    let named = |path: &Path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default()
    };
    let config = files.iter().any(|path| named(path) == "config.json");
    let safetensors = files
        .iter()
        .any(|path| named(path).ends_with(".safetensors"));
    if config && safetensors {
        return FolderModel::Weights;
    }
    let models: Vec<&PathBuf> = files
        .iter()
        .filter(|path| named_gguf(path))
        .filter(|path| !named(path).starts_with("mmproj"))
        .filter(|path| first_or_whole(&named(path)))
        .collect();
    match models.as_slice() {
        [model] => FolderModel::Gguf((*model).clone()),
        _ => FolderModel::Other,
    }
}

/// The draft of an add whose artifact is a folder that holds one GGUF model: for an engine that
/// reads GGUF files, the same draft with the file inside as its artifact; for an engine that reads
/// only model folders, the refusal that names the file (`model_folder_holds_gguf`). Any other draft
/// is returned as it came.
pub(crate) fn with_folder_model(draft: ModelDraft) -> Result<ModelDraft, ProductError> {
    // A converted FreeToken checkpoint embeds GGUF metadata alongside its FTW weights.
    // Keep the folder intact even when the metadata is its only .gguf file.
    if draft.backend == "freetoken" && draft.artifact.join("source_metadata.gguf").is_file() {
        return Ok(draft);
    }
    if draft.model_ref.is_some() || !draft.artifact.is_dir() {
        return Ok(draft);
    }
    let file = match folder_model(&draft.artifact) {
        FolderModel::Gguf(file) => file,
        FolderModel::Weights => return Ok(draft),
        FolderModel::Other => return refuse_unless_weights(draft),
    };
    let reads_gguf = draft
        .backend
        .parse::<BackendKind>()
        .is_ok_and(|kind| kind.capabilities().profile.models != ModelFormat::Own);
    if reads_gguf {
        Ok(ModelDraft {
            artifact: file,
            ..draft
        })
    } else {
        Err(ProductError::ModelFolderHoldsGguf {
            path: draft.artifact,
            file,
        })
    }
}

/// A folder that is neither a Hugging Face model folder nor one GGUF model, given to an engine that
/// reads only Hugging Face model folders (vLLM): refused with the reason. Any other engine's draft
/// passes as it came (Edge0 names the members of its own folder, `setup_fault`).
fn refuse_unless_weights(draft: ModelDraft) -> Result<ModelDraft, ProductError> {
    // best effort: an engine this build does not know reads no Hugging Face folder of its own
    let kind = draft.backend.parse::<BackendKind>().ok();
    if !kind.is_some_and(reads_only_weights) {
        return Ok(draft);
    }
    Err(ProductError::ModelFolderNotWeights {
        path: draft.artifact,
        engine: kind.map_or_else(String::new, |kind| kind.as_str().to_owned()),
    })
}

/// Whether `kind` reads only Hugging Face model folders (vLLM).
pub(crate) fn reads_only_weights(kind: BackendKind) -> bool {
    kind.capabilities().profile.models == ModelFormat::Own
        && crate::product::recipes::support_formats(kind)
            == [crate::product::types::ModelFormat::HfDirectory]
}

/// The file a Hugging Face model folder lacks: `config.json`, else a `*.safetensors` file; `None`
/// for a folder that has both. The add refuses such a folder (`refuse_unless_weights`) and a card
/// of an older build names the same file (`setup_fault`).
pub(crate) fn missing_weights_member(dir: &Path) -> Option<&'static str> {
    let names: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_file())
        .map(|entry| entry.file_name().to_string_lossy().to_ascii_lowercase())
        .collect();
    if !names.iter().any(|name| name == "config.json") {
        return Some("config.json");
    }
    (!names.iter().any(|name| name.ends_with(".safetensors"))).then_some("*.safetensors")
}

/// Whether a GGUF file name is a whole model or the first shard of a split one; a later shard is
/// part of the model its first shard names.
fn first_or_whole(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".gguf") else {
        return true;
    };
    let Some((head, total)) = stem.rsplit_once("-of-") else {
        return true;
    };
    let Some((_, index)) = head.rsplit_once('-') else {
        return true;
    };
    let digits = |text: &str| text.len() == 5 && text.bytes().all(|byte| byte.is_ascii_digit());
    !(digits(index) && digits(total)) || index == "00001"
}
