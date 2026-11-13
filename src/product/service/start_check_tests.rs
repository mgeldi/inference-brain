//! WIN-210 and WIN-213: a start the engine could not load is refused before the daemon is asked
//! (so the model that runs keeps running), with a code the window words; and a file that is no
//! whole GGUF is refused when it is added.

use super::profile_edit_tests::AcceptAll;
use super::start_check::refuse_unstartable;
use super::*;
use crate::product::types::ModelDraft;
use crate::testkit::{TempDir, WHOLE_GGUF};
use serde_json::json;

fn catalog(model_dir: &std::path::Path, rows: &str) -> String {
    format!("[settings]\nmodel_dir = '{}'\n{rows}", model_dir.display())
}

#[test]
fn a_start_of_a_file_that_is_gone_or_no_gguf_is_refused_and_any_other_goes_to_the_daemon() {
    let temp = TempDir::new("start-check");
    let models = temp.join("models");
    temp.write("models/whole.gguf", WHOLE_GGUF);
    temp.write("models/empty.gguf", Vec::<u8>::new());
    temp.write("models/notes.gguf", "my notes");
    let text = catalog(
        &models,
        "[[models]]\nkey = 'whole'\nfile = 'whole.gguf'\n\n[[models]]\nkey = 'empty'\nfile = 'empty.gguf'\n\n[[models]]\nkey = 'notes'\nfile = 'notes.gguf'\n\n[[models]]\nkey = 'gone'\nfile = 'gone.gguf'\n\n[[models]]\nkey = 'remote'\nfile = ''\nmodel_ref = 'org/model'\n",
    );
    assert!(refuse_unstartable(&text, "whole").is_ok());
    assert!(refuse_unstartable(&text, "remote").is_ok());
    assert!(refuse_unstartable(&text, "an-alias").is_ok());
    let refused = |key: &str| refuse_unstartable(&text, key).expect_err(key).job_result();
    assert_eq!(
        refused("empty"),
        Some(json!({"error_code": "model_file_unsound", "fault": "empty"}))
    );
    assert_eq!(
        refused("notes"),
        Some(json!({"error_code": "model_file_unsound", "fault": "not_gguf"}))
    );
    assert_eq!(
        refused("gone"),
        Some(json!({"error_code": "model_file_gone", "model": "gone"}))
    );
}

#[test]
fn a_file_that_is_no_gguf_is_not_added() {
    let temp = TempDir::new("register-unsound");
    let notes = temp.write("notes.gguf", "my notes");
    let service = ProductService::open_with_validator(
        ProductPaths::from_root(temp.join("app")),
        "unused-control-binary".into(),
        Arc::new(AcceptAll),
    )
    .expect("a service");
    let job = service.inner.jobs.create("test", temp.join("job.log"));
    let error = service
        .run_action(
            ProductAction::RegisterModel {
                draft: ModelDraft {
                    key: "notes".into(),
                    display_name: "notes".into(),
                    backend: "llama-cpp".into(),
                    runtime_id: "llama-cpp".into(),
                    artifact: notes,
                    model_ref: None,
                    context: 4096,
                    fields: json!({}),
                },
            },
            &job,
        )
        .expect_err("a text file is no model");
    assert!(
        matches!(
            error,
            ProductError::ModelFileUnsound {
                fault: "not_gguf",
                ..
            }
        ),
        "{error:?}"
    );
}
