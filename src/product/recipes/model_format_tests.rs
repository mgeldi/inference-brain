//! What the support matrix says an engine reads is a code of `ModelFormat`, never a sentence: the
//! window words the codes in its own languages (`engines.format.<code>`), and a sentence in the protocol
//! would show in English in the German window.

use super::support_matrix;
use crate::backend_kind::BackendKind;
use crate::product::types::ModelFormat;

#[test]
fn every_engine_reads_one_kind_of_model_by_a_code_and_the_codes_are_words_on_the_wire() {
    let expected = [
        (BackendKind::LlamaCpp, ModelFormat::Gguf, "gguf"),
        (BackendKind::Vllm, ModelFormat::HfDirectory, "hf_directory"),
        (
            BackendKind::NInfer,
            ModelFormat::NinferArtifact,
            "ninfer_artifact",
        ),
        (
            BackendKind::FreeToken,
            ModelFormat::FtwDirectory,
            "ftw_directory",
        ),
        (BackendKind::Strata, ModelFormat::GgufPack, "gguf_pack"),
        (
            BackendKind::PolyStrata,
            ModelFormat::GgufSingle,
            "gguf_single",
        ),
    ];
    let matrix = support_matrix();
    for (kind, format, word) in expected {
        let row = matrix
            .iter()
            .find(|row| row.backend == kind.as_str())
            .unwrap_or_else(|| panic!("{} has no support row", kind.as_str()));
        assert_eq!(row.model_formats, [format], "{}", kind.as_str());
        let wire = serde_json::to_value(&row.model_formats).expect("a JSON array");
        assert_eq!(wire, serde_json::json!([word]), "{}", kind.as_str());
    }
}

#[test]
fn a_sentence_is_no_model_format() {
    let sentence =
        serde_json::json!(["GGUF plus compatible pack, MTP, tokenizer and expert profile"]);

    assert!(serde_json::from_value::<Vec<ModelFormat>>(sentence).is_err());
}
