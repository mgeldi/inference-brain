//! An archived row as the daemon publishes it, and as the two ports read it: the card is listed by
//! the control API and absent from the public port, and a start that names it is refused by its key.
//! The fixture catalog is the synthetic one of `tests/fixtures/catalog.toml`, the weights are the
//! sparse files `daemon_over` makes, and no daemon, socket or model folder of the machine is touched.

use super::model_rows::{catalog_daemon, model_mut, row_of, rows_of};
use super::*;
use crate::config::{ModelArchive, ModelSource};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::protocol::status::ProcessState;
use serde_json::json;

/// The archived state of a row, as the catalog would state it.
fn card(at: &str, freed: u64) -> ModelArchive {
    ModelArchive {
        archived_at: at.to_owned(),
        freed_bytes: freed,
    }
}

/// The origin a download recorded.
fn origin() -> ModelSource {
    ModelSource {
        repo: "someone/something".to_owned(),
        revision: Some("aabbcc".to_owned()),
        files: vec!["something.gguf".to_owned()],
        sha256: vec!["e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_owned()],
    }
}

/// The word of a row's `availability`, `archived_at` or `source.repo`.
fn field<'a>(row: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    row.get(key).and_then(serde_json::Value::as_str)
}

/// The number of a row's `freed_bytes`.
fn number(row: &serde_json::Value, key: &str) -> Option<u64> {
    row.get(key).and_then(serde_json::Value::as_u64)
}

#[test]
fn the_control_api_lists_a_card_as_archived_with_its_state_and_its_origin() {
    let temp = TempDir::new("supervisor-archived-row");
    let daemon = catalog_daemon(&temp, |config| {
        let row = model_mut(config, "ninfer-test");
        row.archive = Some(card("2026-11-04T09:12:31Z", 4096));
        row.source = Some(origin());
    });
    let row = row_of(&daemon, "ninfer-test");
    assert_eq!(field(&row, "availability"), Some("archived"), "{row}");
    assert_eq!(row["available"], json!(false), "{row}");
    assert_eq!(
        field(&row, "archived_at"),
        Some("2026-11-04T09:12:31Z"),
        "{row}"
    );
    assert_eq!(number(&row, "freed_bytes"), Some(4096), "{row}");
    assert_eq!(
        row["source"]["repo"].as_str(),
        Some("someone/something"),
        "{row}"
    );
    assert_eq!(
        row["source"]["files"].as_array().map(Vec::len),
        Some(1),
        "the origin rides the row a client needs it on: {row}"
    );
    assert_eq!(row["source"]["revision"].as_str(), Some("aabbcc"), "{row}");
    // The artifact of a card answers on its own whether the weights came back, which is what
    // `UnarchiveModel` asks of the same row.
    assert_eq!(
        row["artifact_available"],
        json!(true),
        "the fixture's weights are there, and the row says so under the archive: {row}"
    );
    // The other rows of the same catalog are listed as they were: no card's keys on a live row.
    let live = row_of(&daemon, "llama-test");
    assert_eq!(field(&live, "availability"), Some("available"), "{live}");
    assert!(live.get("archived_at").is_none(), "{live}");
    assert!(live.get("freed_bytes").is_none(), "{live}");
    assert!(live.get("source").is_none(), "{live}");
}

#[test]
fn a_card_of_an_engine_that_fetches_its_own_weights_states_no_origin_and_nothing_freed() {
    let temp = TempDir::new("supervisor-archived-remote");
    let daemon = catalog_daemon(&temp, |config| {
        model_mut(config, "vllm-test").archive = Some(card("2026-11-04T09:12:31Z", 0));
    });
    let row = row_of(&daemon, "vllm-test");
    assert_eq!(field(&row, "availability"), Some("archived"), "{row}");
    assert_eq!(number(&row, "freed_bytes"), Some(0), "{row}");
    assert!(
        row.get("source").is_none(),
        "a card with no recorded origin states none: {row}"
    );
}

#[test]
fn the_public_port_has_no_row_for_a_card_and_no_role_name_of_one() {
    // The routing view is the catalog knowledge of the public port: `GET /v1/models`, the name a
    // request may send, and the role names of a row all read it. A card is in none of them, so a
    // request naming one is a request naming no model, in this routing mode.
    let temp = TempDir::new("supervisor-archived-routing");
    let daemon = catalog_daemon(&temp, |config| {
        model_mut(config, "llama-test").archive = Some(card("2026-11-04T09:12:31Z", 7));
        config.roles.insert(
            "kept".to_owned(),
            crate::config::Role {
                name: "kept".to_owned(),
                model: "llama-test".to_owned(),
                mode: None,
            },
        );
    });
    let view = daemon.routing_view();
    let keys = view
        .models
        .iter()
        .map(|row| row.key.as_str())
        .collect::<Vec<_>>();
    assert!(
        !keys.contains(&"llama-test"),
        "the card is no row of the port: {keys:?}"
    );
    let roles = view
        .models
        .iter()
        .flat_map(|row| row.roles.iter().map(|role| role.name.as_str()))
        .collect::<Vec<_>>();
    assert!(
        !roles.contains(&"kept"),
        "and no role name of it: {roles:?}"
    );
    // The control API's own document lists it, in the same publish.
    assert_eq!(
        field(&row_of(&daemon, "llama-test"), "availability"),
        Some("archived"),
        "the two documents differ in exactly this"
    );
}

#[test]
fn the_public_model_list_a_client_reads_holds_no_card_and_no_alias_of_one() {
    let temp = TempDir::new("supervisor-archived-public-list");
    let daemon = catalog_daemon(&temp, |config| {
        for key in ["llama-test", "ninfer-test"] {
            model_mut(config, key).archive = Some(card("2026-11-04T09:12:31Z", 0));
        }
    });
    let view = daemon.routing_view();
    let listed = view
        .models
        .iter()
        .flat_map(|row| {
            std::iter::once(row.key.as_str())
                .chain(row.aliases.iter().map(String::as_str))
                .chain(row.roles.iter().map(|role| role.name.as_str()))
        })
        .collect::<Vec<_>>();
    assert!(
        !listed.iter().any(|name| name.starts_with("llama-test")),
        "the card and its names are gone from the port: {listed:?}"
    );
    assert!(
        !listed.iter().any(|name| name.starts_with("ninfer-test")),
        "and so is the second card: {listed:?}"
    );
    assert_eq!(
        rows_of(&daemon)
            .iter()
            .filter(|row| field(row, "availability") == Some("archived"))
            .count(),
        2,
        "the control API lists them, in the same publish"
    );
}

#[test]
fn a_start_of_a_card_is_refused_by_its_key_and_leaves_the_daemon_serving() {
    let temp = TempDir::new("supervisor-archived-switch");
    let mut daemon = catalog_daemon(&temp, |config| {
        model_mut(config, "ninfer-test").archive = Some(card("2026-11-04T09:12:31Z", 0));
    });
    let request = LaunchRequest {
        model: "ninfer-test".to_string(),
        preset: "balanced".to_string(),
        port: None,
        extra_args: Vec::new(),
    };
    let error = daemon
        .switch(request, EventKind::Switched)
        .expect_err("a card starts nowhere");
    let body = error.reply().1;
    assert!(body.contains("ninfer-test"), "{body}");
    assert!(body.contains("archived"), "{body}");
    // The refusal is the catalog's own, reached through the launch layer, and it is the code the
    // control route answers with (`control_protocol::archived`, whose test is the route's own).
    assert!(
        crate::control_protocol::archived::is_archived_refusal(&error),
        "the refusal is named by the archived code: {body}"
    );
    // The daemon is undisturbed: nothing ran, and the model that runs is still none.
    let status = daemon.status_dto();
    assert_eq!(status.state, ProcessState::Stopped);
    assert_eq!(status.model, None);
}

#[test]
fn a_card_named_by_an_alias_of_it_is_refused_by_the_same_words() {
    let temp = TempDir::new("supervisor-archived-alias");
    let mut daemon = catalog_daemon(&temp, |config| {
        let row = model_mut(config, "ninfer-test");
        row.archive = Some(card("2026-11-04T09:12:31Z", 0));
        row.alias = "ninfer-test,ninfer-card".to_owned();
    });
    let request = LaunchRequest {
        model: "ninfer-card".to_string(),
        preset: "balanced".to_string(),
        port: None,
        extra_args: Vec::new(),
    };
    let body = daemon
        .switch(request, EventKind::Switched)
        .expect_err("the alias reaches the card")
        .reply()
        .1;
    assert!(body.contains("ninfer-test"), "{body}");
    assert!(body.contains("archived"), "{body}");
}

#[test]
fn a_preview_of_a_card_still_resolves_its_launch() {
    // A reader that lists the catalog — `ib dry-run`, the statistics, the model list — resolves the
    // row: the card is a fact of the catalog, and the refusal belongs to a start.
    let temp = TempDir::new("supervisor-archived-preview");
    let daemon = catalog_daemon(&temp, |config| {
        model_mut(config, "llama-test").archive = Some(card("2026-11-04T09:12:31Z", 0));
    });
    let catalog = daemon.config_snapshot();
    let builds = daemon.engine_builds();
    let plan = LaunchPlan::resolve(
        &catalog,
        &builds,
        &LaunchRequest {
            model: "llama-test".to_string(),
            preset: "balanced".to_string(),
            port: None,
            extra_args: Vec::new(),
        },
        LaunchRole::Preview,
    );
    assert!(plan.is_ok(), "the preview of a card's launch resolves");
    assert!(
        catalog
            .launchable_model("llama-test")
            .is_err_and(|error| matches!(error, crate::config::ConfigError::ModelArchived { .. })),
        "and the start of the same row is refused"
    );
}
