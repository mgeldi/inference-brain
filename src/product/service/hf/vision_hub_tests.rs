//! The picture reader and the hub: `SetVision` finding the reader in the listing of the repository a
//! model came from, fetching it verified, and the default a download that adds a model gives it.
//! The hub is the loopback one of `fake_hub_tests`; it serves one body for every file, so a test
//! lists each reader with the digest of that body, or with another digest to see a refusal. The
//! repository, the files and every name are invented.

use super::add_tests::{RUNTIME, catalog_text, with_engine};
use super::fake_hub_tests::{COMMIT, FakeHub, Fixture, REPO, Serving, staged_parts, weights};
use crate::product::types::{DownloadAdd, ModelDraft};
use crate::product::{ProductAction, ProductError};
use crate::testkit::{Gguf, PATIENCE, wait_until};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const MODEL_FILE: &str = "Widget-7B-Q4_K_M.gguf";

/// A listing of the fixture repository: the model file, and the readers given as name, size and
/// the digest the hub states for them.
fn listing(model: (u64, &str), readers: &[(&str, u64, &str)]) -> Value {
    let mut siblings = vec![json!({
        "rfilename": MODEL_FILE, "size": model.0,
        "lfs": { "sha256": model.1, "size": model.0 }
    })];
    for (name, bytes, digest) in readers {
        siblings.push(json!({
            "rfilename": name, "size": bytes, "lfs": { "sha256": digest, "size": bytes }
        }));
    }
    json!({
        "id": REPO, "sha": COMMIT, "gated": false, "private": false,
        "tags": ["gguf"], "cardData": { "license": "mit" }, "siblings": siblings
    })
}

fn digest_of(body: &[u8]) -> String {
    hex::encode(Sha256::digest(body))
}

/// A GGUF whose template names an image part and whose header sizes a cache.
fn seeing_model() -> Vec<u8> {
    model_with_template("{{ '<start_of_image>' }}")
}

/// The same header with a template that is `text`.
fn model_with_template(text: &str) -> Vec<u8> {
    Gguf::new()
        .string("general.architecture", "widget")
        .string("tokenizer.chat_template", text)
        .number("widget.context_length", 8192)
        .number("widget.block_count", 32)
        .number("widget.embedding_length", 4096)
        .number("widget.attention.head_count", 32)
        .number("widget.attention.head_count_kv", 8)
        .bytes()
}

fn reader_target(fixture: &Fixture, name: &str) -> PathBuf {
    fixture
        .service
        .inner
        .paths
        .models
        .join("acme-lab")
        .join("widget-7b-gguf")
        .join(name)
}

/// A hub that serves `body` for every file and lists the model and `readers`, a fixture on it with
/// the engine installed, and the model `widget` registered from the repository.
fn registered(body: Vec<u8>, readers: &[(&str, u64, &str)]) -> (FakeHub, Fixture) {
    let hub = FakeHub::start(
        vec![(
            REPO,
            listing((body.len() as u64, &digest_of(&body)), readers),
        )],
        json!([]),
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    let artifact = fixture.tmp.write("elsewhere/widget.gguf", seeing_model());
    fixture
        .run(ProductAction::RegisterModel {
            draft: ModelDraft {
                key: "widget".to_owned(),
                display_name: "Widget".to_owned(),
                backend: "llama-cpp".to_owned(),
                runtime_id: RUNTIME.to_owned(),
                artifact,
                model_ref: Some(REPO.to_owned()),
                context: 8192,
                fields: json!({}),
            },
        })
        .expect("the model is registered");
    (hub, fixture)
}

fn on() -> ProductAction {
    ProductAction::SetVision {
        key: "widget".into(),
        on: true,
        file: None,
    }
}

fn resolves(hub: &FakeHub) -> Vec<String> {
    hub.requests()
        .into_iter()
        .filter(|seen| seen.path.contains("/resolve/"))
        .map(|seen| seen.path)
        .collect()
}

fn reader_of(fixture: &Fixture) -> Option<String> {
    let text = catalog_text(fixture);
    let root: toml::Table = text.parse().expect("the catalog parses");
    root["models"].as_array()?.iter().find_map(|row| {
        (row["key"].as_str() == Some("widget"))
            .then(|| row.get("mmproj")?.as_str().map(str::to_owned))
            .flatten()
    })
}

#[test]
fn on_fetches_the_reader_the_repository_lists_chosen_by_the_engines_words_and_verified() {
    let (body, digest) = weights(32 * 1024);
    let size = body.len() as u64;
    let readers = [
        ("mmproj-BF16.gguf", size * 2, "9".repeat(64)),
        ("mmproj-F16.gguf", size, digest),
    ];
    let listed: Vec<(&str, u64, &str)> = readers
        .iter()
        .map(|(name, bytes, sha)| (*name, *bytes, sha.as_str()))
        .collect();
    let (hub, fixture) = registered(body.clone(), &listed);

    let (result, _) = fixture.run(on()).expect("on fetches and writes");

    assert_eq!(result["vision"], "on", "{result}");
    let target = reader_target(&fixture, "mmproj-F16.gguf");
    assert_eq!(std::fs::read(&target).expect("the reader is there"), body);
    assert_eq!(reader_of(&fixture), target.to_str().map(str::to_owned));
    let asked = resolves(&hub);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].ends_with("/mmproj-F16.gguf"),
        "F16 first for llama.cpp: {asked:?}"
    );
    assert!(staged_parts(&fixture.service.inner.paths).is_empty());
}

#[test]
fn a_digest_the_hub_did_not_publish_for_the_bytes_leaves_no_file_and_no_row_change() {
    let (body, _) = weights(16 * 1024);
    let size = body.len() as u64;
    let wrong = "7".repeat(64);
    let (_hub, fixture) = registered(body, &[("mmproj-F16.gguf", size, wrong.as_str())]);
    let before = std::fs::read(fixture.service.catalog_path()).expect("the catalog");

    let refused = fixture.run(on()).unwrap_err();

    assert!(matches!(refused, ProductError::HuggingFace(_)), "{refused}");
    assert!(!reader_target(&fixture, "mmproj-F16.gguf").exists());
    assert!(staged_parts(&fixture.service.inner.paths).is_empty());
    assert_eq!(
        std::fs::read(fixture.service.catalog_path()).expect("the catalog"),
        before,
        "the row is untouched"
    );
}

#[test]
fn a_repository_that_lists_no_reader_is_no_projector_found() {
    let (body, _) = weights(8 * 1024);
    let (hub, fixture) = registered(body, &[]);
    let before = std::fs::read(fixture.service.catalog_path()).expect("the catalog");

    let refused = fixture.run(on()).unwrap_err();

    assert!(
        matches!(refused, ProductError::NoProjectorFound { ref key } if key == "widget"),
        "{refused}"
    );
    assert!(resolves(&hub).is_empty(), "nothing was fetched");
    assert_eq!(
        std::fs::read(fixture.service.catalog_path()).expect("the catalog"),
        before
    );
}

#[test]
fn a_reader_already_in_the_models_folder_is_not_fetched_again() {
    let (body, digest) = weights(8 * 1024);
    let size = body.len() as u64;
    let (hub, fixture) = registered(body.clone(), &[("mmproj-F16.gguf", size, digest.as_str())]);
    let target = reader_target(&fixture, "mmproj-F16.gguf");
    std::fs::create_dir_all(target.parent().expect("a folder")).expect("the folder");
    std::fs::write(&target, &body).expect("the reader is there");

    fixture.run(on()).expect("on takes it");

    assert!(resolves(&hub).is_empty(), "no byte was asked for");
    assert_eq!(reader_of(&fixture), target.to_str().map(str::to_owned));
}

#[test]
fn a_cancel_while_the_reader_comes_down_ends_the_job_and_leaves_the_row() {
    let (body, digest) = weights(300 * 1024);
    let size = body.len() as u64;
    let listed = listing((size, &digest), &[("mmproj-F16.gguf", size, &digest)]);
    let hub = FakeHub::start(
        vec![(REPO, listed)],
        json!([]),
        Serving::Paced {
            first: 128 * 1024,
            body,
        },
    );
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    let artifact = fixture.tmp.write("elsewhere/widget.gguf", seeing_model());
    fixture
        .run(ProductAction::RegisterModel {
            draft: ModelDraft {
                key: "widget".to_owned(),
                display_name: "Widget".to_owned(),
                backend: "llama-cpp".to_owned(),
                runtime_id: RUNTIME.to_owned(),
                artifact,
                model_ref: Some(REPO.to_owned()),
                context: 8192,
                fields: json!({}),
            },
        })
        .expect("the model is registered");
    let before = std::fs::read(fixture.service.catalog_path()).expect("the catalog");
    let (service, job) = (fixture.service.clone(), fixture.job.clone());
    let running = std::thread::spawn(move || service.run_action(on(), &job));

    wait_until("the first bytes to be staged", PATIENCE, || {
        fixture.snapshot().downloaded_bytes == 128 * 1024
    });
    fixture
        .service
        .cancel_job(fixture.job.id())
        .expect("the job is running");
    hub.release();

    let error = running
        .join()
        .expect("the job ended")
        .expect_err("a cancel is no success");
    assert_eq!(error.to_string(), "operation cancelled");
    assert!(!reader_target(&fixture, "mmproj-F16.gguf").exists());
    assert_eq!(
        std::fs::read(fixture.service.catalog_path()).expect("the catalog"),
        before,
        "no row change"
    );
}

// --- the default of a download that adds a model --------------------------------------------------------

fn add() -> DownloadAdd {
    DownloadAdd {
        key: "widget-7b".to_owned(),
        display_name: "Widget 7B".to_owned(),
        backend: "llama-cpp".to_owned(),
        runtime_id: RUNTIME.to_owned(),
        context: 8192,
        fields: json!({}),
    }
}

/// The download-add of the seeing model, on a hub that lists a reader of `reader_bytes` with
/// `reader_digest`, and a card of `card_mib`.
fn added(
    card_mib: u64,
    reader_bytes: u64,
    reader_digest: Option<&str>,
) -> (FakeHub, Fixture, Value) {
    let body = seeing_model();
    let digest = digest_of(&body);
    let size = body.len() as u64;
    let reader_digest = reader_digest.unwrap_or(digest.as_str()).to_owned();
    let hub = FakeHub::start(
        vec![(
            REPO,
            listing(
                (size, &digest),
                &[("mmproj-F16.gguf", reader_bytes, &reader_digest)],
            ),
        )],
        json!([]),
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    fixture.set_gpu("Test card", card_mib);
    let (result, _) = fixture
        .run(ProductAction::DownloadModel {
            repo: REPO.to_owned(),
            file: MODEL_FILE.to_owned(),
            expected_sha256: digest,
            add: Some(add()),
            parts: Vec::new(),
        })
        .expect("the model arrives and is added");
    (hub, fixture, result)
}

fn added_reader(fixture: &Fixture) -> Option<String> {
    let text = catalog_text(fixture);
    let root: toml::Table = text.parse().expect("the catalog parses");
    root["models"]
        .as_array()?
        .iter()
        .find_map(|row| row.get("mmproj")?.as_str().map(str::to_owned))
}

#[test]
fn a_model_that_reads_images_arrives_with_its_reader_when_it_fits_easily() {
    let body_size = seeing_model().len() as u64;
    let (hub, fixture, result) = added(24 * 1024, body_size, None);

    assert_eq!(result["added"]["key"], "widget-7b", "{result}");
    assert_eq!(result["vision"], "on", "{result}");
    assert!(result.get("vision_error").is_none(), "{result}");
    let target = reader_target(&fixture, "mmproj-F16.gguf");
    assert!(target.is_file());
    assert_eq!(added_reader(&fixture), target.to_str().map(str::to_owned));
    assert_eq!(resolves(&hub).len(), 2, "the model and its reader");
}

#[test]
fn a_reader_that_does_not_fit_easily_is_not_fetched_and_the_word_says_off() {
    // 40 GiB of reader on a 24 GiB card.
    let (hub, fixture, result) = added(24 * 1024, 40 * 1024 * 1024 * 1024, None);

    assert_eq!(result["added"]["key"], "widget-7b", "{result}");
    assert_eq!(result["vision"], "off", "{result}");
    assert_eq!(
        resolves(&hub).len(),
        1,
        "only the model: {:?}",
        resolves(&hub)
    );
    assert_eq!(added_reader(&fixture), None, "the row is as it was written");
}

#[test]
fn a_reader_that_cannot_be_fetched_leaves_the_model_added_and_says_failed_with_the_words() {
    let body_size = seeing_model().len() as u64;
    let wrong = "5".repeat(64);
    let (_hub, fixture, result) = added(24 * 1024, body_size, Some(&wrong));

    assert_eq!(
        result["added"]["key"], "widget-7b",
        "the model stays: {result}"
    );
    assert_eq!(result["vision"], "failed", "{result}");
    assert!(
        result["vision_error"]
            .as_str()
            .is_some_and(|words| !words.is_empty()),
        "{result}"
    );
    assert_eq!(added_reader(&fixture), None);
    assert!(!reader_target(&fixture, "mmproj-F16.gguf").exists());
}

/// The download-add of a model whose template is `template`, on a hub that lists `readers`.
fn added_with_template(template: &str, readers: bool) -> (FakeHub, Fixture, Value) {
    let body = model_with_template(template);
    let digest = digest_of(&body);
    let size = body.len() as u64;
    let listed: Vec<(&str, u64, &str)> = if readers {
        vec![("mmproj-F16.gguf", size, digest.as_str())]
    } else {
        Vec::new()
    };
    let hub = FakeHub::start(
        vec![(REPO, listing((size, &digest), &listed))],
        json!([]),
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    fixture.set_gpu("Test card", 24 * 1024);
    let (result, _) = fixture
        .run(ProductAction::DownloadModel {
            repo: REPO.to_owned(),
            file: MODEL_FILE.to_owned(),
            expected_sha256: digest,
            add: Some(add()),
            parts: Vec::new(),
        })
        .expect("the model arrives and is added");
    (hub, fixture, result)
}

#[test]
fn a_model_whose_template_names_no_image_still_gets_the_reader_its_repository_lists() {
    // MiniCPM-V, InternVL and Phi-3.5-vision look like this: the file cannot say "no", the
    // repository's listing decides.
    let (hub, fixture, result) = added_with_template("{{ messages }}", true);

    assert_eq!(result["vision"], "on", "{result}");
    assert!(reader_target(&fixture, "mmproj-F16.gguf").is_file());
    assert_eq!(resolves(&hub).len(), 2, "the model and its reader");
}

#[test]
fn a_model_whose_repository_lists_no_reader_is_added_with_no_word() {
    let (hub, fixture, result) = added_with_template("{{ messages }}", false);

    assert!(result.get("vision").is_none(), "{result}");
    assert_eq!(added_reader(&fixture), None);
    assert_eq!(resolves(&hub).len(), 1, "only the model");
}
