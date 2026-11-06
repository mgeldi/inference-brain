//! What the file of a downloaded model says of its row (Task PR1): the `reasoning` capability a row
//! gains when its own chat template speaks of thinking, and the row of a file that says nothing.
//! A template that states neither word, one longer than the reader's bound and a caller's own
//! capabilities are here too. The hub is the loopback one of `fake_hub_tests`; the file it serves is
//! a synthetic GGUF from `testkit::gguf`. Nothing is downloaded from a real hub, no model runs and
//! no name of a real one appears.

use super::add_guard_tests::daemon_catalog;
use super::add_tests::{RUNTIME, action, catalog_text, with_engine};
use super::fake_hub_tests::{FakeHub, Fixture, REPO, Serving, repo_info, target_path};
use crate::product::types::DownloadAdd;
use crate::testkit::Gguf;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The template of a model that thinks: the flag a converter writes and the block it wraps.
const THINKING: &str =
    "{% if enable_thinking %}<think>{{ reasoning }}</think>{% endif %}<|im_start|>assistant\n";
/// The template of a model that answers at once.
const PLAIN: &str = "<|im_start|>user\n{{ messages }}\n<|im_start|>assistant\n";

/// A GGUF document whose chat template is `text`: metadata only, no tensors.
fn gguf_with(text: &str) -> Vec<u8> {
    Gguf::new()
        .string("general.architecture", "widget")
        .string("tokenizer.chat_template", text)
        .number("widget.context_length", 32_768)
        .number("widget.block_count", 32)
        .bytes()
}

/// A hub serving one file of `body`, and the digest a download of it verifies.
fn served_bytes(body: Vec<u8>) -> (FakeHub, String) {
    let digest = format!("{:x}", Sha256::digest(&body));
    let size = u64::try_from(body.len()).expect("a small fixture");
    let hub = FakeHub::start(
        vec![(REPO, repo_info(&digest, size, Some("mit"), false))],
        json!([]),
        Serving::Whole(body),
    );
    (hub, digest)
}

/// The row a download carries, with `fields` as the caller stated them.
fn add(fields: Value) -> DownloadAdd {
    DownloadAdd {
        key: "widget-7b".to_owned(),
        display_name: "Widget 7B".to_owned(),
        backend: "llama-cpp".to_owned(),
        runtime_id: RUNTIME.to_owned(),
        context: 32_768,
        fields,
    }
}

/// The download of a GGUF whose template is `text`, ended with the file in place: the fixture after
/// it, with the hub it is served by kept alive beside it.
fn downloaded(text: &str, fields: Value) -> (FakeHub, Fixture) {
    let (hub, digest) = served_bytes(gguf_with(text));
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    let (result, _words) = fixture
        .run(action(&digest, Some(add(fields))))
        .expect("the file arrives and the row is written");
    assert!(
        result.get("add_error").is_none(),
        "the row is written: {result}"
    );
    assert!(target_path(&fixture.service.inner.paths).is_file());
    (hub, fixture)
}

#[test]
fn a_downloaded_model_whose_template_thinks_is_registered_as_one_that_thinks() {
    let (_hub, fixture) = downloaded(THINKING, json!({}));

    let catalog = catalog_text(&fixture);
    assert!(catalog.contains("key = \"widget-7b\""), "{catalog}");
    assert!(
        catalog.contains("capabilities = [\"reasoning\"]"),
        "the file's own template names the capability: {catalog}"
    );
    // The catalog validator takes the word: the catalog loads as the daemon loads it.
    let rows = daemon_catalog(&fixture).models;
    let row = rows
        .iter()
        .find(|model| model.key == "widget-7b")
        .expect("the download's row");
    assert_eq!(row.capabilities, ["reasoning".to_owned()]);
}

#[test]
fn a_downloaded_model_whose_template_states_neither_word_gains_nothing() {
    let (_hub, fixture) = downloaded(PLAIN, json!({}));

    let catalog = catalog_text(&fixture);
    assert!(catalog.contains("key = \"widget-7b\""), "{catalog}");
    assert!(
        !catalog.contains("capabilities"),
        "a template that speaks of no thinking adds no capability: {catalog}"
    );
}

#[test]
fn a_template_the_reader_will_not_keep_is_unknown_and_adds_nothing() {
    // Past the reader's bound a template is stepped over: the file says nothing either way, and a
    // row is never built on "cannot tell".
    let over = format!("{}\n<think>", "<|im_start|>user\n".repeat(30_000));
    assert!(over.len() > 256 * 1024, "the fixture is over the bound");

    let (_hub, fixture) = downloaded(&over, json!({}));

    let catalog = catalog_text(&fixture);
    assert!(catalog.contains("key = \"widget-7b\""), "{catalog}");
    assert!(!catalog.contains("capabilities"), "{catalog}");
}

#[test]
fn the_capabilities_a_caller_stated_stand_and_the_file_adds_its_word() {
    let (_hub, fixture) = downloaded(THINKING, json!({ "capabilities": ["coding"] }));

    let rows = daemon_catalog(&fixture).models;
    let row = rows
        .iter()
        .find(|model| model.key == "widget-7b")
        .expect("the download's row");
    assert_eq!(
        row.capabilities,
        ["coding".to_owned(), "reasoning".to_owned()],
        "nothing the person stated is lost, and the file's word is added once"
    );
}

#[test]
fn a_file_that_is_no_gguf_gains_nothing() {
    let (hub, digest) = served_bytes(b"not a model file at all".to_vec());
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);

    let (result, _words) = fixture
        .run(action(&digest, Some(add(json!({})))))
        .expect("the file arrives and the row is written");
    assert!(result.get("add_error").is_none(), "{result}");

    let catalog = catalog_text(&fixture);
    assert!(catalog.contains("key = \"widget-7b\""), "{catalog}");
    assert!(
        !catalog.contains("capabilities"),
        "a file the reader cannot read says nothing: {catalog}"
    );
}
