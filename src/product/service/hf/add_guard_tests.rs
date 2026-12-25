//! What keeps a download's row from doing harm to the owner's real catalog (fix round 1):
//! the names the daemon knows are never reused, everything about the row that needs no byte is
//! refused before one is asked for, a validator that refuses leaves the catalog as it was, and the
//! key is chosen at the write, not when the window picked it. The hub is the loopback one of
//! `fake_hub_tests`; the repository, the file and every name are invented.

use super::HfError;
use super::add_tests::{FILE, RUNTIME, action, catalog_text, row, served, with_engine};
use super::fake_hub_tests::{
    FakeHub, Fixture, REPO, Serving, repo_info, staged_parts, target_path, weights,
};
use super::register::free_key;
use crate::config::Config;
use crate::product::service::{CatalogBinding, UserCatalog};
use crate::product::types::{DownloadAdd, ModelDraft};
use crate::product::{CatalogValidator, Cause, ProductAction, ProductError};
use crate::sync::LockExt;
use crate::testkit::{PATIENCE, wait_until};
use serde_json::json;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A user catalog row of the model `key`, which wins over the shared catalog's row of that key as a
/// whole.
pub(super) fn user_row(key: &str) -> String {
    format!(
        "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"mine\"\n\
         context = 2048\nquant = \"Q4\"\nkv = \"q8_0\"\nbackend = \"llama-cpp\"\n\
         backend_kind = \"llama-cpp\"\nbackend_runtime = \"{RUNTIME}\"\nhint = \"mine\"\n\
         args = [\"-t\", \"2\"]\n"
    )
}

/// Points the service at its own catalog and at the user catalog `text`, as a daemon that names
/// both would, and returns the user catalog's path.
pub(super) fn bind_user_catalog(fixture: &Fixture, text: &str) -> PathBuf {
    let user = fixture.tmp.write("home/inference-brain/catalog.toml", text);
    let binding = CatalogBinding {
        catalog: fixture.service.catalog_path(),
        user_catalog: UserCatalog::Named(user.clone()),
        local_config: None,
    };
    assert!(fixture.service.bind(binding).is_some());
    user
}

/// A model of somebody's own, registered the way the person registers one.
pub(super) fn register(fixture: &Fixture, key: &str, fields: serde_json::Value) {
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
                fields,
            },
        })
        .expect("a row of somebody's own");
}

/// The catalog the daemon would load from the fixture's files: the shared one and the user's.
pub(super) fn daemon_catalog(fixture: &Fixture) -> Config {
    let binding = fixture.service.binding();
    binding
        .load_as_daemon(&catalog_text(fixture))
        .expect("the catalog loads as the daemon loads it")
}

// --- the names the daemon knows ---------------------------------------------------------------------

#[test]
fn a_key_the_user_catalog_has_is_numbered_so_the_daemon_runs_the_downloaded_file() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    // A catalog the daemon loads has a default model; the user catalog adds a row of the key.
    register(&fixture, "other", json!({}));
    let user = bind_user_catalog(&fixture, &user_row("widget-7b"));
    let user_before = std::fs::read(&user).expect("the user catalog");

    let (result, message) = fixture
        .run(action(&digest, Some(row("widget-7b"))))
        .expect("the download goes through");

    // The shared file has no `widget-7b`, and the user catalog's row would have replaced the new
    // one as a whole: the daemon would have launched the user's file under the downloaded one's key.
    assert_eq!(result["added"]["key"], "widget-7b-2", "{result}");
    assert!(message.contains("`widget-7b-2`"), "{message}");
    let launched = daemon_catalog(&fixture);
    let own = launched
        .model("widget-7b-2")
        .expect("the key the job reports is a model");
    assert_eq!(
        Path::new(&own.file),
        target_path(&fixture.service.inner.paths),
        "the key names the file that came down"
    );
    assert_eq!(
        launched
            .model("widget-7b")
            .map(|model| model.purpose.as_str()),
        Some("mine"),
        "the user's own row is still the one `widget-7b` names"
    );
    assert_eq!(std::fs::read(&user).expect("the user catalog"), user_before);
}

#[test]
fn a_name_an_alias_or_a_served_id_holds_is_numbered_instead_of_refused_after_the_transfer() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    // One row aliases the key the download will ask for, another reports under the next number.
    register(&fixture, "other", json!({ "alias": "widget-7b" }));
    register(
        &fixture,
        "second",
        json!({ "served_model_id": "widget-7b-2" }),
    );

    let (result, _message) = fixture
        .run(action(&digest, Some(row("widget-7b"))))
        .expect("the download goes through");

    assert_eq!(result["added"]["key"], "widget-7b-3", "{result}");
    assert!(result.get("add_error").is_none(), "{result}");
    // The merged catalog is one the daemon loads: no name is claimed twice.
    let launched = daemon_catalog(&fixture);
    assert!(launched.model("widget-7b-3").is_some());
}

#[test]
fn a_role_name_of_the_user_catalog_is_a_taken_name_too() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    register(&fixture, "other", json!({}));
    bind_user_catalog(&fixture, "[roles]\nwidget-7b = { model = \"other\" }\n");

    let (result, _message) = fixture
        .run(action(&digest, Some(row("widget-7b"))))
        .expect("the download goes through");

    assert_eq!(result["added"]["key"], "widget-7b-2", "{result}");
    assert!(daemon_catalog(&fixture).model("widget-7b-2").is_some());
}

#[test]
fn a_key_that_would_launch_another_row_is_refused_with_nothing_written_and_the_file_kept() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    // A catalog with no model has no default yet, so the daemon cannot load it as it stands and
    // its names are not to be had from it. The user catalog has a row of the key, and the candidate
    // (whose first model is its default) would load with that row winning over the download's.
    bind_user_catalog(&fixture, &user_row("widget-7b"));
    let before = catalog_text(&fixture);
    assert!(
        fixture.service.binding().load_as_daemon(&before).is_err(),
        "premise: the catalog as it stands is not one the daemon loads"
    );

    let (result, message) = fixture
        .run(action(&digest, Some(row("widget-7b"))))
        .expect("a row that cannot be written does not undo a verified file");

    assert!(
        target_path(&fixture.service.inner.paths).is_file(),
        "the verified file stays"
    );
    assert!(result.get("added").is_none(), "{result}");
    assert!(
        result["add_error"]
            .as_str()
            .is_some_and(|words| words.contains("`widget-7b` is another model's")),
        "{result}"
    );
    assert!(
        message.contains("could not be added to your models"),
        "{message}"
    );
    assert_eq!(catalog_text(&fixture), before, "no catalog was written");
}

// --- everything that needs no byte is refused before one is asked for ---------------------------------

fn refused_before_a_byte(add: DownloadAdd, expect: &str) {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    let tree = fixture.tree();
    let catalog = catalog_text(&fixture);

    let error = fixture
        .run(action(&digest, Some(add)))
        .expect_err("a row nobody could write is not worth the download");

    assert!(error.to_string().contains(expect), "{error}");
    assert!(
        hub.requests().is_empty(),
        "the hub was not asked: {:?}",
        hub.requests()
    );
    assert_eq!(fixture.tree(), tree, "nothing was staged or written");
    assert_eq!(catalog_text(&fixture), catalog);
}

#[test]
fn a_context_of_zero_is_refused_before_a_byte_is_asked_for() {
    let mut add = row("widget-7b");
    add.context = 0;
    refused_before_a_byte(add, "context length must be greater than zero");
}

#[test]
fn fields_that_are_not_an_object_are_refused_before_a_byte_is_asked_for() {
    for fields in [json!(null), json!(["not", "an", "object"]), json!("text")] {
        let mut add = row("widget-7b");
        add.fields = fields;
        refused_before_a_byte(add, "model fields must be a JSON object");
    }
}

#[test]
fn a_secret_in_plain_text_is_refused_before_a_byte_is_asked_for() {
    let mut add = row("widget-7b");
    add.fields = json!({ "env": ["HF_TOKEN=hf_not_a_real_token_0123456789"] });
    refused_before_a_byte(add, "sensitive environment value");
}

#[test]
fn a_key_with_no_room_for_its_number_is_refused_before_a_byte_is_asked_for() {
    // 96 bytes is a key; 92 or more leaves no room for `-2`..`-9999`.
    let add = row(&"k".repeat(92));
    refused_before_a_byte(add, "model key");
    // The longest key that always fits is still taken.
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    let (result, _message) = fixture
        .run(action(&digest, Some(row(&"k".repeat(91)))))
        .expect("a key with room for its number is a key");
    assert_eq!(result["added"]["key"], "k".repeat(91), "{result}");
}

#[test]
fn a_catalog_with_every_number_taken_has_no_free_key_and_says_so() {
    let wanted = "widget-7b";
    let mut taken: HashSet<String> = (2..=9_999)
        .map(|number| format!("{wanted}-{number}"))
        .collect();
    taken.insert(wanted.to_owned());
    let error = free_key(&taken, wanted).expect_err("every number up to the last is taken");
    assert!(
        matches!(&error, HfError::NoFreeKey { key } if key == wanted),
        "{error}"
    );
    assert!(error.to_string().contains("`widget-7b-9999`"), "{error}");
    // One number free, and it is the one chosen: a row is never replaced instead.
    taken.remove("widget-7b-9999");
    assert_eq!(
        free_key(&taken, wanted).as_deref().ok(),
        Some("widget-7b-9999")
    );
}

// --- the key is chosen at the write ------------------------------------------------------------------

/// The download of the invented file with its first bytes in and the rest held by the hub.
struct Held {
    hub: FakeHub,
    fixture: Fixture,
    running: std::thread::JoinHandle<Result<(serde_json::Value, String), ProductError>>,
}

fn held(add: DownloadAdd) -> Held {
    let (body, digest) = weights(300 * 1024);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        json!([]),
        Serving::Paced {
            first: 128 * 1024,
            body,
        },
    );
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    let (job, service) = (fixture.job.clone(), fixture.service.clone());
    let running = std::thread::spawn(move || {
        service.run_action(
            ProductAction::DownloadModel {
                repo: REPO.to_owned(),
                file: FILE.to_owned(),
                expected_sha256: digest,
                add: Some(add),
                parts: Vec::new(),
            },
            &job,
        )
    });
    wait_until("the first bytes to be staged", PATIENCE, || {
        fixture.snapshot().downloaded_bytes == 128 * 1024
    });
    Held {
        hub,
        fixture,
        running,
    }
}

#[test]
fn the_key_is_chosen_when_the_row_is_written_not_when_the_download_starts() {
    let held = held(row("widget-7b"));
    // The bytes are still coming down. A row of the key appears now, so a key picked at the start
    // would be taken by the time the file is in place.
    register(&held.fixture, "widget-7b", json!({}));
    held.hub.release();

    let (result, _message) = held
        .running
        .join()
        .expect("the job ended")
        .expect("the download goes through");

    assert_eq!(result["added"]["key"], "widget-7b-2", "{result}");
    let rows = held.fixture.service.snapshot().catalog.models;
    let kept = rows
        .iter()
        .find(|model| model.key == "widget-7b")
        .expect("the row that appeared is still there");
    assert_eq!(kept.display_name, "Somebody's widget-7b", "not replaced");
    assert_eq!(rows.len(), 2);
}

#[test]
fn an_engine_removed_while_the_bytes_come_down_leaves_the_file_and_says_so() {
    let held = held(row("widget-7b"));
    held.fixture
        .service
        .inner
        .snapshot
        .lock_recover()
        .runtimes
        .clear();
    held.hub.release();

    let (result, message) = held
        .running
        .join()
        .expect("the job ended")
        .expect("a row that cannot be written does not undo a verified file");

    assert!(target_path(&held.fixture.service.inner.paths).is_file());
    assert!(result.get("added").is_none(), "{result}");
    assert!(
        result["add_error"]
            .as_str()
            .is_some_and(|words| words.contains(RUNTIME)),
        "{result}"
    );
    assert!(message.contains("could not be added"), "{message}");
}

// --- the validator has the last word -----------------------------------------------------------------

/// A validator that refuses every catalog, as `ib doctor` would.
struct Reject;

impl CatalogValidator for Reject {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Err(Cause::message("error: the validator said no"))
    }
}

#[test]
fn a_validator_that_refuses_leaves_the_catalog_as_it_was_and_the_file_where_it_is() {
    let (hub, digest) = served();
    let fixture = Fixture::with_validator(&hub, Arc::new(Reject));
    with_engine(&fixture);
    let before = catalog_text(&fixture);

    let (result, message) = fixture
        .run(action(&digest, Some(row("widget-7b"))))
        .expect("a row that cannot be written does not undo a verified file");

    assert!(
        target_path(&fixture.service.inner.paths).is_file(),
        "the verified file stays"
    );
    assert!(result.get("added").is_none(), "{result}");
    assert_eq!(
        result["add_error"], "error: the validator said no",
        "{result}"
    );
    assert!(
        message.contains("could not be added to your models"),
        "{message}"
    );
    assert_eq!(catalog_text(&fixture), before, "byte for byte as it was");
    assert!(staged_parts(&fixture.service.inner.paths).is_empty());
}

#[test]
fn a_native_pack_for_the_wrong_runtime_stops_before_the_download() {
    let (hub, digest) = served();
    let fixture = Fixture::at(&hub);
    with_engine(&fixture);
    for file in ["Synthetic.basalt", "Synthetic.ninfer"] {
        let result = fixture.run(ProductAction::DownloadModel {
            repo: REPO.to_owned(),
            file: file.to_owned(),
            expected_sha256: digest.clone(),
            add: Some(row("demo")),
            parts: Vec::new(),
        });
        assert!(matches!(
            result,
            Err(ProductError::EngineCannotReadModel { .. })
        ));
    }
    assert!(hub.requests().is_empty());
}
