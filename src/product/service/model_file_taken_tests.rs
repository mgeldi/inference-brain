//! A file that is already the model of a card is not added as a second card: the catalog
//! is read for a row that names the same file, relative to `model_dir` or absolute, by its real
//! path, and an archived card does not hold its file.

use super::actions::{Registration, holder_of_file};
use crate::testkit::TempDir;

fn catalog(model_dir: &std::path::Path, rows: &str) -> String {
    format!("[settings]\nmodel_dir = '{}'\n{rows}", model_dir.display())
}

#[test]
fn a_file_another_card_names_is_taken_and_an_archived_card_holds_none() {
    let temp = TempDir::new("model-file-taken");
    let file = temp.write("models/qwen.gguf", "GGUF");
    let other = temp.write("models/other.gguf", "GGUF");
    let dir = temp.join("models");
    let text = catalog(
        &dir,
        "[[models]]\nkey = 'qwen'\nfile = 'qwen.gguf'\n\n[[models]]\nkey = 'old'\nfile = 'other.gguf'\n[models.archive]\narchived_at = '2026-11-12'\n",
    );
    assert_eq!(
        holder_of_file(&text, &file, "qwen-2").as_deref(),
        Some("qwen")
    );
    // The same card again is the card itself (an archived card that is downloaded again).
    assert_eq!(holder_of_file(&text, &file, "qwen"), None);
    assert_eq!(holder_of_file(&text, &other, "new"), None);
}

#[test]
fn a_download_added_as_it_is_is_refused_like_a_file_on_this_pc() {
    // "Diese Datei hinzufügen" on a download whose file already was "gpt-oss 20B" gave a
    // second card `gpt-oss-20b-mxfp4-2`: the check skipped every draft that names its repository.
    let temp = TempDir::new("model-file-taken-hf");
    let file = temp.write("models/gpt-oss-20b-MXFP4.gguf", "GGUF");
    let text = catalog(
        &temp.join("models"),
        "[[models]]\nkey = 'gpt-oss-20b-mxfp4'\nfile = 'gpt-oss-20b-MXFP4.gguf'\nmodel_ref = 'ggml-org/gpt-oss-20b-GGUF'\n",
    );
    let draft = crate::product::types::ModelDraft {
        key: "gpt-oss-20b-mxfp4-2".to_owned(),
        display_name: "gpt-oss-20b-MXFP4".to_owned(),
        backend: "llama-cpp".to_owned(),
        runtime_id: "llama-cpp".to_owned(),
        artifact: file,
        model_ref: Some("ggml-org/gpt-oss-20b-GGUF".to_owned()),
        context: 32768,
        fields: serde_json::Value::Null,
    };
    let refusal = Registration::Ordinary.check(&text, &draft).unwrap_err();
    assert!(
        matches!(refusal, crate::product::ProductError::ModelFileTaken { ref key, .. } if key == "gpt-oss-20b-mxfp4")
    );
    let poly = crate::product::types::ModelDraft {
        backend: "polystrata".into(),
        ..draft.clone()
    };
    assert!(Registration::BackendCatalog.check(&text, &poly).is_ok());
    assert!(Registration::BackendCatalog.check(&text, &draft).is_err());
    assert!(
        Registration::BackendCatalog
            .check(
                &text,
                &crate::product::types::ModelDraft {
                    key: "gpt-oss-20b-mxfp4".into(),
                    ..poly
                }
            )
            .is_err()
    );
    // A hub id with no file here holds nothing.
    let fetched = crate::product::types::ModelDraft {
        artifact: temp.join("models/missing"),
        ..draft
    };
    assert!(Registration::Ordinary.check(&text, &fetched).is_ok());
}

#[test]
fn the_refusal_names_the_card_for_the_window_to_word() {
    let refusal = crate::product::ProductError::ModelFileTaken {
        path: std::path::PathBuf::from("qwen.gguf"),
        key: "qwen".to_owned(),
    };
    assert_eq!(
        refusal.job_result(),
        Some(serde_json::json!({"error_code": "model_file_taken", "model": "qwen"}))
    );
}
