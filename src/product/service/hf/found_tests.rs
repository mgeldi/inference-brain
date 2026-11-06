//! The row of a model file that was already in the models folder (T-09Z3 c, `register_found_model`): the
//! key is chosen at the write, under the catalog's write lock, against the names the daemon would find
//! in use then — the shared file, the user catalog, an alias, a served id and every row another writer
//! added — and no row is ever replaced. The chain starts the row it wrote, by the key it is given back.

use super::add_guard_tests::{bind_user_catalog, daemon_catalog, register, user_row};
use super::add_tests::{RUNTIME, served, with_engine};
use super::fake_hub_tests::Fixture;
use crate::product::ProductService;
use crate::product::types::ModelDraft;
use serde_json::json;
use std::path::Path;
use std::sync::{Arc, Barrier};

fn found(fixture: &Fixture, key: &str, file: &str) -> ModelDraft {
    let artifact = fixture.tmp.join("models/found").join(file);
    std::fs::create_dir_all(artifact.parent().expect("a parent")).expect("the models folder");
    std::fs::write(&artifact, b"GGUF").expect("a model file");
    ModelDraft {
        key: key.to_owned(),
        display_name: format!("Found {file}"),
        backend: "llama-cpp".to_owned(),
        runtime_id: RUNTIME.to_owned(),
        artifact,
        model_ref: Some("example-org/Found-GGUF".to_owned()),
        context: 8_192,
        fields: json!({}),
    }
}

fn write(
    service: &ProductService,
    draft: &ModelDraft,
) -> Result<String, crate::product::ProductError> {
    service.register_found_model(&service.binding(), draft)
}

#[test]
fn a_key_the_user_catalog_has_is_numbered_so_the_daemon_runs_the_file_that_was_found() {
    let (hub, _digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    register(&fixture, "other", json!({}));
    let user = bind_user_catalog(&fixture, &user_row("tiny-model"));
    let user_before = std::fs::read(&user).expect("the user catalog");
    let draft = found(&fixture, "tiny-model", "tiny.gguf");

    let key = write(&fixture.service, &draft).expect("the row is written");

    // The shared file has no `tiny-model`, and the user catalog's row would replace the new one as a
    // whole: the daemon would launch the person's own file under the found file's key.
    assert_eq!(key, "tiny-model-2");
    let launched = daemon_catalog(&fixture);
    let own = launched
        .model(&key)
        .expect("the key that was given back is a model");
    assert_eq!(
        Path::new(&own.file),
        draft.artifact,
        "the key names the file that was found"
    );
    assert_eq!(
        launched
            .model("tiny-model")
            .map(|model| model.purpose.as_str()),
        Some("mine"),
        "the user's own row is still the one `tiny-model` names"
    );
    assert_eq!(std::fs::read(&user).expect("the user catalog"), user_before);
}

#[test]
fn an_alias_a_served_id_and_a_row_of_the_shared_file_are_all_counted_and_none_is_replaced() {
    let (hub, _digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    register(&fixture, "tiny-model", json!({}));
    register(&fixture, "aliased", json!({ "alias": "tiny-model-2" }));
    register(
        &fixture,
        "served",
        json!({ "served_model_id": "tiny-model-3" }),
    );
    let draft = found(&fixture, "tiny-model", "tiny.gguf");

    let key = write(&fixture.service, &draft).expect("the row is written");

    assert_eq!(key, "tiny-model-4");
    let rows = fixture.service.snapshot().catalog.models;
    assert_eq!(
        rows.len(),
        4,
        "the three rows that were there, and the new one"
    );
    let kept = rows
        .iter()
        .find(|row| row.key == "tiny-model")
        .expect("the row of that key");
    assert_eq!(kept.display_name, "Somebody's tiny-model", "not replaced");
}

#[test]
fn two_writers_asking_for_one_key_at_once_get_two_keys_and_both_rows_stay() {
    // The race of the chain: another window's registration (or a second setup) and this one both look,
    // find no row, and write. The write is under the catalog's lock and counts what it finds then.
    let (hub, _digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    register(&fixture, "other", json!({}));
    let drafts = [
        found(&fixture, "tiny-model", "first.gguf"),
        found(&fixture, "tiny-model", "second.gguf"),
    ];
    let barrier = Arc::new(Barrier::new(drafts.len()));

    let keys = std::thread::scope(|scope| {
        let handles = drafts
            .iter()
            .map(|draft| {
                let (service, barrier) = (&fixture.service, Arc::clone(&barrier));
                scope.spawn(move || {
                    barrier.wait();
                    write(service, draft).expect("the row is written")
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("the writer ends"))
            .collect::<Vec<_>>()
    });

    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(sorted, ["tiny-model", "tiny-model-2"], "{keys:?}");
    let launched = daemon_catalog(&fixture);
    for (draft, key) in drafts.iter().zip(&keys) {
        let row = launched
            .model(key)
            .expect("every key that was given back is a model");
        assert_eq!(
            Path::new(&row.file),
            draft.artifact,
            "{key} names the file it was written for"
        );
    }
}

#[test]
fn a_row_for_an_engine_that_is_not_installed_is_refused_and_nothing_is_written() {
    let (hub, _digest) = served();
    let fixture = Fixture::at(&hub);
    let draft = ModelDraft {
        runtime_id: "no-such-engine".to_owned(),
        ..found(&fixture, "tiny-model", "tiny.gguf")
    };

    let refused = write(&fixture.service, &draft);

    assert!(refused.is_err(), "{refused:?}");
    assert!(fixture.service.snapshot().catalog.models.is_empty());
}
