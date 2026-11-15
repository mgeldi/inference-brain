//! A file another card runs is refused before anything is prepared for it. Added with PolyStrata,
//! the tokenizer preparation ran first and left `<key>.prepared` for a card that was never made
//! (build B acceptance); now the refusal comes before it, and nothing is run.

use super::*;
use crate::product::{ModelDraft, ProductPaths, RuntimeOwnership};
use crate::testkit::TempDir;
use serde_json::json;

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

fn adopted(id: &str, program: PathBuf, runtime_dir: Option<PathBuf>) -> ProductAction {
    ProductAction::AdoptRuntime {
        registration: RuntimeRegistration {
            id: id.into(),
            backend: id.into(),
            label: id.into(),
            version: "1".into(),
            program,
            runtime_dir,
            ownership: RuntimeOwnership::Adopted,
            source: None,
            integrity: None,
            previous: Vec::new(),
        },
    }
}

fn draft(key: &str, engine: &str, artifact: PathBuf) -> ModelDraft {
    ModelDraft {
        key: key.into(),
        display_name: key.into(),
        backend: engine.into(),
        runtime_id: engine.into(),
        artifact,
        model_ref: None,
        context: 4096,
        fields: json!({}),
    }
}

#[test]
fn a_taken_file_is_refused_before_its_polystrata_tokenizer_is_prepared() {
    let temp = TempDir::new("register-order");
    let service = ProductService::open_with_validator(
        ProductPaths::from_root(temp.join("app")),
        "unused-control-binary".into(),
        Arc::new(AcceptAll),
    )
    .unwrap();
    let job = |name: &str| service.inner.jobs.create(name, temp.join("job.log"));
    let llama = temp.write("llama/llama-server", "not a program");
    service
        .run_action(adopted("llama-cpp", llama, None), &job("adopt-llama"))
        .unwrap();
    // A program that cannot run: a preparation that started would fail with its own error.
    let python = temp.write("poly/python/python.exe", "not a program");
    service
        .run_action(
            adopted("polystrata", python, Some(temp.join("poly"))),
            &job("adopt-poly"),
        )
        .unwrap();
    let file = temp.write("models/qwen.gguf", crate::testkit::Gguf::new().bytes());
    service
        .run_action(
            ProductAction::RegisterModel {
                draft: draft("qwen", "llama-cpp", file.clone()),
            },
            &job("register-llama"),
        )
        .unwrap();

    let refused = service
        .run_action(
            ProductAction::RegisterModel {
                draft: draft("qwen-poly", "polystrata", file),
            },
            &job("register-poly"),
        )
        .unwrap_err();

    assert!(
        matches!(refused, ProductError::ModelFileTaken { ref key, .. } if key == "qwen"),
        "{refused}"
    );
    let models = service.catalog_text().unwrap();
    assert!(!models.contains("qwen-poly"), "{models}");
    let prepared = std::fs::read_dir(temp.join("app"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().contains("prepared"));
    assert!(!prepared, "no preparation folder was made");
}
