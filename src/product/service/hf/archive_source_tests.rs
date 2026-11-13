//! The origin a download leaves on the row it adds (D3): the repository, the commit the bytes were
//! asked at, the file and the digest the hub published, recorded in `[models.source]` of that row.
//! It is what a later "download again" of an archived card asks with, so the card keeps it through
//! the archive and the unarchive. The hub is the loopback one of `fake_hub_tests`; the repository,
//! the file, the commit and every digest are invented, and the engine is the test's own program.

use super::add_tests::{FILE, RUNTIME, action, catalog_text, row, served, with_engine};
use super::fake_hub_tests::{COMMIT, Fixture, REPO, target_path};
use crate::config::parse_config;
use crate::product::types::ModelDraft;
use crate::product::{ProductAction, ProductPaths};
use serde_json::json;

/// The origin of the row of the file the fixtures serve, as the catalog the write made states it.
fn source_of(text: &str, key: &str) -> Option<crate::config::ModelSource> {
    parse_config(text)
        .expect("the catalog the download wrote loads")
        .model(key)
        .and_then(|row| row.source.clone())
}

/// The row of `key` in `text`, from its `[[models]]` header to the next.
fn row_of<'a>(text: &'a str, key: &str) -> &'a str {
    text.split("[[models]]")
        .find(|row| row.contains(&format!("key = \"{key}\"")))
        .unwrap_or_else(|| panic!("the catalog has no row of {key}: {text}"))
}

#[test]
fn a_download_that_adds_a_row_records_where_the_file_came_from() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    let (result, _) = fixture
        .run(action(&digest, Some(row("widget-7b"))))
        .expect("the download and the row go through");
    assert_eq!(result["added"]["key"], json!("widget-7b"), "{result}");
    let text = catalog_text(&fixture);
    let row = row_of(&text, "widget-7b");
    assert!(
        row.contains("[models.source]"),
        "the row states where its file came from: {row}"
    );
    assert!(
        row.contains("repo = \"acme-lab/widget-7b-gguf\""),
        "the repository is recorded: {row}"
    );
    assert!(
        row.contains(&format!("revision = \"{COMMIT}\"")),
        "the commit the bytes were asked at: {row}"
    );
    assert!(
        row.contains(&format!("files = [\"{FILE}\"]")),
        "the file of it: {row}"
    );
    assert!(
        row.contains(&format!("sha256 = [\"{digest}\"]")),
        "the digest the hub published for it: {row}"
    );
    let source = source_of(&text, "widget-7b").expect("the row carries the origin");
    assert_eq!(source.repo, REPO);
    assert_eq!(source.revision.as_deref(), Some(COMMIT));
    assert_eq!(source.files, [FILE]);
    assert_eq!(source.sha256, [digest]);
    assert!(
        source.digests_match_files(),
        "one file, one digest: the origin is a shape the loader accepts"
    );
    assert!(
        target_path(&fixture.service.inner.paths).exists(),
        "and the file is where the row says it is"
    );
}

#[test]
fn a_download_of_no_row_records_no_origin() {
    // The file waits in the models folder for the person's own action: no row, so no card, and the
    // download records nothing about it in the catalog.
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    fixture
        .run(action(&digest, None))
        .expect("the download goes through");
    let text = catalog_text(&fixture);
    assert!(
        !text.contains("models.source"),
        "no row was added, so no origin is stated: {text}"
    );
}

#[test]
fn the_card_of_a_downloaded_model_keeps_its_origin_through_the_archive() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    let paths: &ProductPaths = &fixture.service.inner.paths;
    fixture
        .run(action(&digest, Some(row("widget-7b"))))
        .expect("the download adds the row");
    assert!(
        catalog_text(&fixture).contains("[models.source]"),
        "the row of a download states where the file came from"
    );
    // A second row, of a file the test made, takes the default: a card is a row nothing in the
    // catalog points at, and the product's refusal of the default is the rule that keeps it so.
    std::fs::create_dir_all(&paths.models).expect("the models folder");
    std::fs::write(
        paths.models.join("handmade.gguf"),
        crate::testkit::WHOLE_GGUF,
    )
    .and_then(|()| {
        std::fs::OpenOptions::new()
            .write(true)
            .open(paths.models.join("handmade.gguf"))
    })
    .and_then(|file| file.set_len(1024))
    .expect("the file the second row names");
    fixture
        .run(ProductAction::RegisterModel {
            draft: ModelDraft {
                key: "handmade".to_owned(),
                display_name: "Handmade".to_owned(),
                backend: "llama-cpp".to_owned(),
                runtime_id: RUNTIME.to_owned(),
                artifact: paths.models.join("handmade.gguf"),
                model_ref: None,
                context: 4096,
                fields: json!({}),
            },
        })
        .expect("the second row is registered");
    fixture
        .run(ProductAction::SetDefaultModel {
            key: "handmade".to_owned(),
        })
        .expect("the second row is the default");
    fixture
        .run(ProductAction::SaveSettings {
            settings: json!({ "fallback_model": "handmade" }),
        })
        .expect("and the fallback of the row that archived is the second row");
    // The card: the data goes, the origin stays.
    fixture
        .run(ProductAction::ArchiveModel {
            key: "widget-7b".to_owned(),
            source: None,
        })
        .expect("the model of the download's own row archives");
    let text = catalog_text(&fixture);
    let row = row_of(&text, "widget-7b");
    assert!(
        row.contains("[models.archive]"),
        "the card is archived: {row}"
    );
    assert!(
        row.contains("[models.source]") && row.contains("repo = \"acme-lab/widget-7b-gguf\""),
        "and the card keeps what it was downloaded from: {row}"
    );
    assert!(!target_path(paths).exists(), "the data went");
    assert!(
        source_of(&text, "widget-7b")
            .expect("the card states its origin")
            .digests_match_files(),
        "the origin a re-download asks with is a shape the loader accepts"
    );
    // The card cannot come back before the file does.
    fixture
        .run(ProductAction::UnarchiveModel {
            key: "widget-7b".to_owned(),
        })
        .expect_err("the file is gone, so the card cannot be a model yet");
    assert!(
        catalog_text(&fixture).contains("[models.archive]"),
        "the refusal wrote nothing"
    );
    // The download again: the file is there, and the card becomes a model with its origin.
    fixture
        .run(action(&digest, None))
        .expect("the download again brings the file");
    fixture
        .run(ProductAction::UnarchiveModel {
            key: "widget-7b".to_owned(),
        })
        .expect("with the file there the card is a model again");
    let text = catalog_text(&fixture);
    assert!(!text.contains("[models.archive]"), "{text}");
    let source = source_of(&text, "widget-7b").expect("the origin survived both writes");
    assert_eq!(
        source.sha256,
        [digest],
        "the digest a re-download checks against"
    );
    assert!(target_path(paths).exists());
}

#[test]
fn a_row_the_person_registers_by_hand_states_no_origin() {
    // `RegisterModel` is the action of a row the owner writes: no download, no repository, and the
    // loader of the candidate is the only judge. The origin is the download's own record.
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    let paths: &ProductPaths = &fixture.service.inner.paths;
    std::fs::create_dir_all(&paths.models).expect("the models folder");
    std::fs::write(
        paths.models.join("handmade.gguf"),
        crate::testkit::WHOLE_GGUF,
    )
    .and_then(|()| {
        std::fs::OpenOptions::new()
            .write(true)
            .open(paths.models.join("handmade.gguf"))
    })
    .and_then(|file| file.set_len(1024))
    .expect("the file the row names");
    let draft = ModelDraft {
        key: "handmade".to_owned(),
        display_name: "Handmade".to_owned(),
        backend: "llama-cpp".to_owned(),
        runtime_id: RUNTIME.to_owned(),
        artifact: paths.models.join("handmade.gguf"),
        model_ref: None,
        context: 4096,
        fields: json!({}),
    };
    fixture
        .run(ProductAction::RegisterModel { draft })
        .expect("the row is registered");
    let text = catalog_text(&fixture);
    assert!(
        row_of(&text, "handmade").contains("handmade.gguf"),
        "{text}"
    );
    assert!(
        !text.contains("models.source"),
        "a hand-written row records no origin: {text}"
    );
    let _ = digest;
}
