//! What a download does to the catalog (`register`): nothing unless the action carries the
//! row, the row written through the binding the job is pinned to when it does, no row replaced,
//! and a row that cannot be written leaving the verified file where it is. The hub is the loopback
//! one of `fake_hub_tests`; the repository, the file and every name are invented.

use super::fake_hub_tests::{
    FakeHub, Fixture, REPO, Serving, repo_info, staged_parts, target_path, weights,
};
use crate::product::service::CatalogBinding;
use crate::product::types::{DownloadAdd, ModelDraft, RuntimeOwnership, RuntimeRegistration};
use crate::product::{ProductAction, ProductError, catalog};
use serde_json::json;
use std::path::PathBuf;

pub(super) const FILE: &str = "Widget-7B-Q4_K_M.gguf";
pub(super) const RUNTIME: &str = "llama-cpp-test";

pub(super) fn runtime() -> RuntimeRegistration {
    RuntimeRegistration {
        id: RUNTIME.to_owned(),
        backend: "llama-cpp".to_owned(),
        label: "llama.cpp (test)".to_owned(),
        version: "b1".to_owned(),
        program: PathBuf::from("llama-server"),
        runtime_dir: None,
        ownership: RuntimeOwnership::Adopted,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

pub(super) fn row(key: &str) -> DownloadAdd {
    DownloadAdd {
        key: key.to_owned(),
        display_name: "Widget 7B".to_owned(),
        backend: "llama-cpp".to_owned(),
        runtime_id: RUNTIME.to_owned(),
        context: 32_768,
        fields: json!({}),
    }
}

pub(super) fn action(digest: &str, add: Option<DownloadAdd>) -> ProductAction {
    ProductAction::DownloadModel {
        repo: REPO.to_owned(),
        file: FILE.to_owned(),
        expected_sha256: digest.to_owned(),
        add,
        parts: Vec::new(),
    }
}

/// A hub serving a small file, and a service that has the engine the rows name.
pub(super) fn served() -> (FakeHub, String) {
    let (body, digest) = weights(64 * 1024);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        json!([]),
        Serving::Whole(body),
    );
    (hub, digest)
}

/// The engine the rows name, installed, and in the catalog's `[backends]` too, so that the catalog
/// loads as the daemon loads it.
pub(super) fn with_engine(fixture: &Fixture) {
    let mut engine = runtime();
    engine.program = fixture.tmp.join("llama-server");
    // Registered as the product registers one: in the state file, from which the snapshot shows it.
    fixture
        .service
        .upsert_registration(engine.clone())
        .expect("the engine is registered");
    let candidate = catalog::upsert_runtime(&catalog_text(fixture), &engine)
        .expect("the engine is a backend of the catalog");
    std::fs::write(&fixture.service.inner.paths.catalog, candidate)
        .expect("the catalog is written");
}

pub(super) fn catalog_text(fixture: &Fixture) -> String {
    std::fs::read_to_string(&fixture.service.inner.paths.catalog).expect("the catalog is there")
}

#[test]
fn a_download_that_carries_a_row_adds_it_in_place_once_the_file_is_there() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);

    let (result, message) = fixture
        .run(action(&digest, Some(row("widget-7b"))))
        .expect("the file arrives and the row is written");

    let target = target_path(&fixture.service.inner.paths);
    assert!(
        target.is_file(),
        "the verified file is in the models folder"
    );
    assert_eq!(
        result["added"],
        json!({ "key": "widget-7b", "name": "Widget 7B" }),
        "{result}"
    );
    assert!(result.get("add_error").is_none(), "{result}");
    assert!(
        message.contains("added to your models as `widget-7b`"),
        "{message}"
    );
    assert!(!message.contains("no model was registered"), "{message}");

    let catalog = catalog_text(&fixture);
    assert!(catalog.contains("key = \"widget-7b\""), "{catalog}");
    assert!(
        catalog.contains(&format!("model_ref = \"{REPO}\"")),
        "{catalog}"
    );
    assert!(
        catalog.contains(&*target.to_string_lossy()),
        "the row points at the file where it is, nothing is copied: {catalog}"
    );
    let rows = fixture.service.snapshot().catalog.models;
    assert_eq!(rows.len(), 1, "one row, and it is the download's");
    assert_eq!(rows[0].context, 32_768);
}

#[test]
fn a_download_without_a_row_never_touches_the_catalog() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    let before = catalog_text(&fixture);

    let (result, message) = fixture
        .run(action(&digest, None))
        .expect("the file arrives");

    assert!(
        result.get("added").is_none() && result.get("add_error").is_none(),
        "{result}"
    );
    assert!(message.contains("no model was registered"), "{message}");
    assert_eq!(
        catalog_text(&fixture),
        before,
        "the catalog is byte for byte as it was"
    );
}

#[test]
fn a_taken_key_is_numbered_and_no_row_is_replaced() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    // A row of the key the download will ask for appeared while the bytes came down.
    for key in ["widget-7b", "widget-7b-2"] {
        fixture
            .run(ProductAction::RegisterModel {
                draft: ModelDraft {
                    key: key.to_owned(),
                    display_name: format!("Somebody's {key}"),
                    backend: "llama-cpp".to_owned(),
                    runtime_id: RUNTIME.to_owned(),
                    artifact: PathBuf::from("elsewhere.gguf"),
                    model_ref: Some("example-org/Elsewhere".to_owned()),
                    context: 4096,
                    fields: json!({}),
                },
            })
            .expect("a row of somebody's own");
    }

    let (result, _message) = fixture
        .run(action(&digest, Some(row("widget-7b"))))
        .expect("the download goes through");

    assert_eq!(result["added"]["key"], "widget-7b-3", "{result}");
    let rows = fixture.service.snapshot().catalog.models;
    assert_eq!(
        rows.len(),
        3,
        "the two rows that were there, and the new one"
    );
    for key in ["widget-7b", "widget-7b-2"] {
        let kept = rows
            .iter()
            .find(|model| model.key == key)
            .expect("the row is still there");
        assert_eq!(
            kept.display_name,
            format!("Somebody's {key}"),
            "not replaced"
        );
    }
}

#[test]
fn a_catalog_that_moved_while_the_bytes_came_down_refuses_the_row_and_keeps_the_file() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    let before = catalog_text(&fixture);
    // The job was queued for another catalog than the one the service is bound to now.
    let stale = CatalogBinding::of(&fixture.tmp.join("elsewhere/inference-brain.models.toml"));

    let (result, message) = fixture
        .service
        .run_pinned(
            action(&digest, Some(row("widget-7b"))),
            &fixture.job,
            &stale,
        )
        .expect("a row that cannot be written does not undo a verified file");

    assert!(
        target_path(&fixture.service.inner.paths).is_file(),
        "the file stays"
    );
    assert!(result.get("added").is_none(), "{result}");
    let words = result["add_error"]
        .as_str()
        .expect("the words of the refusal");
    assert!(
        words.contains("elsewhere"),
        "the refusal names the catalog it was made for: {words}"
    );
    assert!(
        message.contains("could not be added to your models"),
        "{message}"
    );
    assert!(message.contains("in the models folder"), "{message}");
    assert_eq!(catalog_text(&fixture), before, "no catalog was written");
    assert!(staged_parts(&fixture.service.inner.paths).is_empty());
}

#[test]
fn an_engine_that_is_not_installed_is_refused_before_a_byte_is_asked_for() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    let before = fixture.tree();

    let error = fixture
        .run(action(&digest, Some(row("widget-7b"))))
        .expect_err("a row nobody could write is not worth the download");

    assert!(
        matches!(error, ProductError::RuntimeNotInstalled { .. }),
        "{error}"
    );
    assert!(
        hub.requests().is_empty(),
        "the hub was not asked: {:?}",
        hub.requests()
    );
    assert_eq!(fixture.tree(), before, "nothing was staged or written");
}

#[test]
fn a_key_that_is_not_a_catalog_key_is_refused_before_a_byte_is_asked_for() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);

    let error = fixture
        .run(action(&digest, Some(row("../escape"))))
        .expect_err("a key that names a path is not a key");

    assert!(error.to_string().contains("model key"), "{error}");
    assert!(hub.requests().is_empty(), "the hub was not asked");
}

#[test]
fn the_action_reads_and_writes_the_row_under_the_name_the_window_sends() {
    let text = json!({
        "action": "download_model",
        "repo": REPO,
        "file": FILE,
        "expected_sha256": "0".repeat(64),
        "add": {
            "key": "widget-7b", "display_name": "Widget 7B", "backend": "llama-cpp",
            "runtime_id": RUNTIME, "context": 32768
        }
    });
    let parsed: ProductAction = serde_json::from_value(text).expect("the window's action parses");
    match &parsed {
        ProductAction::DownloadModel { add: Some(add), .. } => {
            assert_eq!(add.key, "widget-7b");
            assert_eq!(add.context, 32_768);
            assert_eq!(
                add.fields,
                json!({}),
                "fields are optional, and read as an object"
            );
        }
        other => panic!("the row was lost: {other:?}"),
    }
    // An older window that sends no row still downloads, and an action without one writes none.
    let bare: ProductAction = serde_json::from_value(json!({
        "action": "download_model", "repo": REPO, "file": FILE, "expected_sha256": "0".repeat(64)
    }))
    .expect("an action without a row parses");
    assert!(matches!(
        bare,
        ProductAction::DownloadModel { add: None, .. }
    ));
    let written = serde_json::to_value(&bare).expect("serialises");
    assert!(written.get("add").is_none(), "no row, no key: {written}");
}
