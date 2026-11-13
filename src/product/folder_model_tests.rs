//! WIN-211: a folder that holds a GGUF is that file to a GGUF engine and is refused to a folder
//! engine; a Hugging Face folder stays a folder.

use super::folder_model::{FolderModel, folder_model, with_folder_model};
use crate::product::ProductError;
use crate::product::types::ModelDraft;
use crate::testkit::{TempDir, WHOLE_GGUF};
use serde_json::json;
use std::path::Path;

fn draft(backend: &str, artifact: &Path) -> ModelDraft {
    ModelDraft {
        key: "folder".into(),
        display_name: "folder".into(),
        backend: backend.into(),
        runtime_id: backend.into(),
        artifact: artifact.to_path_buf(),
        model_ref: None,
        context: 4096,
        fields: json!({}),
    }
}

#[test]
fn a_folder_is_read_by_what_it_holds() {
    let temp = TempDir::new("folder-model");
    let gguf = temp.write("one/qwen.gguf", WHOLE_GGUF);
    temp.write("one/mmproj-qwen.gguf", WHOLE_GGUF);
    assert_eq!(folder_model(&temp.join("one")), FolderModel::Gguf(gguf));
    let first = temp.write("split/q-00001-of-00002.gguf", WHOLE_GGUF);
    temp.write("split/q-00002-of-00002.gguf", WHOLE_GGUF);
    assert_eq!(folder_model(&temp.join("split")), FolderModel::Gguf(first));
    temp.write("hf/config.json", "{}");
    temp.write("hf/model.safetensors", "x");
    temp.write("hf/extra.gguf", WHOLE_GGUF);
    assert_eq!(folder_model(&temp.join("hf")), FolderModel::Weights);
    temp.write("two/a.gguf", WHOLE_GGUF);
    temp.write("two/b.gguf", WHOLE_GGUF);
    assert_eq!(folder_model(&temp.join("two")), FolderModel::Other);
}

#[test]
fn a_gguf_engine_gets_the_file_and_a_folder_engine_is_refused_naming_it() {
    let temp = TempDir::new("folder-model-add");
    let gguf = temp.write("folder/qwen.gguf", WHOLE_GGUF);
    let folder = temp.join("folder");
    let resolved = with_folder_model(draft("llama-cpp", &folder)).expect("llama.cpp reads it");
    assert_eq!(resolved.artifact, gguf);
    let refused = with_folder_model(draft("freetoken", &folder)).expect_err("FreeToken does not");
    assert!(matches!(refused, ProductError::ModelFolderHoldsGguf { .. }));
    assert_eq!(
        refused.job_result().expect("a code")["error_code"],
        "model_folder_holds_gguf"
    );
    let hf = temp.join("hf");
    temp.write("hf/config.json", "{}");
    temp.write("hf/model.safetensors", "x");
    assert_eq!(
        with_folder_model(draft("freetoken", &hf))
            .expect("a model folder")
            .artifact,
        hf
    );
}
