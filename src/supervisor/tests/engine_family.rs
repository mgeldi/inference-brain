//! The engine family `/models` publishes next to the backend kind (`engine_family`), and the
//! slot figures of the two Strata kinds, which give every slot the whole context. The family is
//! what the engine is; the kind is what the catalog calls it: PolyStrata keeps its wire id and is
//! the `strata` family.

use super::*;
use crate::config::Config;
use crate::testkit::backend::isolate_cache_dirs;
use serde_json::Value;
use std::collections::BTreeSet;

const CATALOG: &str = include_str!("../../../tests/fixtures/catalog.toml");
const SLOTS_CATALOG: &str = include_str!("../../../tests/fixtures/slots-catalog.toml");
const POLYSTRATA_CATALOG: &str = include_str!("../../../tests/fixtures/polystrata-catalog.toml");

fn daemon(catalog: &str, temp: &TempDir, edit: impl FnOnce(&mut Config)) -> Supervisor {
    let mut config = crate::config::parse_config(catalog).expect("parse the fixture catalog");
    isolate_cache_dirs(&mut config, temp);
    config.settings.model_dir = temp.join("models");
    edit(&mut config);
    Supervisor::new(config, None)
}

fn rows(daemon: &Supervisor) -> Vec<Value> {
    let document: Value = serde_json::from_str(&daemon.models_json()).unwrap();
    document["models"].as_array().unwrap().clone()
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

#[test]
fn every_row_names_the_family_of_its_kind() {
    let temp = TempDir::new("supervisor");
    let mut kinds = BTreeSet::new();
    for catalog in [CATALOG, SLOTS_CATALOG, POLYSTRATA_CATALOG] {
        for row in rows(&daemon(catalog, &temp, |_| {})) {
            let kind = row["backend_kind"].as_str().unwrap().to_owned();
            let family = match kind.as_str() {
                "polystrata" => "strata",
                other => other,
            };
            assert_eq!(row["engine_family"], family, "{}", row["key"]);
            kinds.insert(kind);
        }
    }
    // Every kind the catalogs can name is among the rows, so every family word was checked.
    let expected: BTreeSet<String> = [
        "llama-cpp",
        "vllm",
        "ninfer",
        "freetoken",
        "strata",
        "polystrata",
    ]
    .map(str::to_owned)
    .into();
    assert_eq!(kinds, expected);
}

#[test]
fn a_strata_row_with_a_batch_publishes_the_full_context_per_slot_and_the_replicated_policy() {
    for (catalog, key, context) in [
        (SLOTS_CATALOG, "strata-single-test", 32_768),
        (POLYSTRATA_CATALOG, "polystrata-test", 131_072),
    ] {
        let temp = TempDir::new("supervisor");
        let batched = daemon(catalog, &temp, |config| {
            let model = config.models.iter_mut().find(|m| m.key == key).unwrap();
            model.args = strings(&["--batch", "4"]);
        });
        let row = rows(&batched)
            .into_iter()
            .find(|row| row["key"] == key)
            .unwrap();
        assert_eq!(row["parallel_slots"], 4, "{key}");
        assert_eq!(row["effective_slots"], 4, "{key}");
        assert_eq!(row["slot_context"], context, "{key}");
        assert_eq!(row["slot_policy"], "replicated", "{key}");
    }
}

#[test]
fn a_strata_row_that_states_no_count_publishes_no_slot_figure_and_no_policy() {
    let temp = TempDir::new("supervisor");
    let plain = daemon(POLYSTRATA_CATALOG, &temp, |_| {});
    let row = rows(&plain)
        .into_iter()
        .find(|row| row["key"] == "polystrata-test")
        .unwrap();
    for field in [
        "parallel_slots",
        "slot_context",
        "effective_slots",
        "slot_policy",
    ] {
        assert_eq!(row[field], Value::Null, "{field}");
    }
}
