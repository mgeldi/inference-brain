//! A folder that holds a GGUF is that file to a GGUF engine and is refused to a folder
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
    assert_eq!(
        with_folder_model(draft("freetoken", &folder))
            .unwrap()
            .artifact,
        gguf
    );
    let refused =
        with_folder_model(draft("vllm", &folder)).expect_err("vLLM needs its weights folder");
    assert!(matches!(refused, ProductError::ModelFolderHoldsGguf { .. }));
    assert_eq!(
        refused.job_result().expect("a code")["error_code"],
        "model_folder_holds_gguf"
    );
    let metadata = temp.write("converted/source_metadata.gguf", WHOLE_GGUF);
    let converted = metadata.parent().unwrap();
    assert_eq!(
        with_folder_model(draft("freetoken", converted))
            .unwrap()
            .artifact,
        converted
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

// Found natively: a copy of an Edge0 folder (no config.json, no safetensors) was added to vLLM and
// became a card "not judged yet" that every start would refuse.
#[test]
fn a_folder_that_is_no_model_folder_is_refused_to_vllm_and_left_to_the_others() {
    let temp = TempDir::new("folder-model-vllm");
    temp.write("edge0/model.json", "{}");
    temp.write("edge0/index.txt", "x");
    let folder = temp.join("edge0");
    let refused = with_folder_model(draft("vllm", &folder)).expect_err("no model folder");
    assert!(
        matches!(refused, ProductError::ModelFolderNotWeights { .. }),
        "{refused}"
    );
    assert!(refused.to_string().contains("config.json"), "{refused}");
    // An engine that names its own folder's members (Edge0) and the GGUF engines judge it themselves.
    for backend in ["edge0", "llama-cpp", "freetoken"] {
        assert!(
            with_folder_model(draft(backend, &folder)).is_ok(),
            "{backend}"
        );
    }
    temp.write("hf/config.json", "{}");
    temp.write("hf/model.safetensors", "x");
    assert!(with_folder_model(draft("vllm", &temp.join("hf"))).is_ok());
}
