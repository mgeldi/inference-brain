//! A file that is already the model of a card is not added as a second card: the catalog
//! is read for a row that names the same file, relative to `model_dir` or absolute, by its real
//! path, and an archived card does not hold its file.

use super::actions::holder_of_file;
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
