//! The slot shape `/models` publishes next to the slot count a launch states: how many requests
//! the launch runs at once (`effective_slots`: the stated count, else the engine's own default)
//! and how its context is shared (`slot_policy`). `parallel_slots`, `slot_context` and the
//! prompt-cache decision keep reading only what the arguments state.

use super::*;
use crate::backends::adapter::adapter;
use crate::config::Config;
use crate::launch::LaunchRequest;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::testkit::backend::isolate_cache_dirs;
use serde_json::{Value, json};

const CATALOG: &str = include_str!("../../../tests/fixtures/catalog.toml");
const SLOTS_CATALOG: &str = include_str!("../../../tests/fixtures/slots-catalog.toml");

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

/// A daemon over `catalog` after `edit` changed it; nothing is launched or read from disk.
fn daemon(catalog: &str, temp: &TempDir, edit: impl FnOnce(&mut Config)) -> Supervisor {
    let mut config = crate::config::parse_config(catalog).expect("parse the fixture catalog");
    isolate_cache_dirs(&mut config, temp);
    config.settings.model_dir = temp.join("models");
    edit(&mut config);
    Supervisor::new(config, None)
}

/// The row of `key` in the daemon's `/models` document.
fn row(daemon: &Supervisor, key: &str) -> Value {
    let document: Value = serde_json::from_str(&daemon.models_json()).unwrap();
    document["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == key)
        .unwrap_or_else(|| panic!("the daemon lists {key}"))
        .clone()
}

/// The three slot fields of `key`'s row, once its arguments are `args`.
fn slots_of(key: &str, args: &[&str]) -> (Value, Value, Value) {
    let temp = TempDir::new("supervisor");
    let daemon = daemon(CATALOG, &temp, |config| {
        config
            .models
            .iter_mut()
            .find(|model| model.key == key)
            .expect("the fixture has the model")
            .args = strings(args);
    });
    let row = row(&daemon, key);
    (
        row["parallel_slots"].clone(),
        row["effective_slots"].clone(),
        row["slot_policy"].clone(),
    )
}

#[test]
fn models_rows_publish_effective_slots_and_slot_policy() {
    let llama = |args: &[&str]| slots_of("llama-test", args);
    // Without `-np` llama.cpp runs auto: four slots over a unified KV cache. The row still says
    // that the launch states no count.
    assert_eq!(
        llama(&[]),
        (Value::Null, json!(4), json!("shared_pool")),
        "no -np"
    );
    assert_eq!(
        llama(&["--parallel", "8"]),
        (json!(8), json!(8), json!("split_evenly"))
    );
    assert_eq!(
        llama(&["-np", "2"]),
        (json!(2), json!(2), json!("split_evenly"))
    );
    // With a count stated, the last KV switch decides: a unified cache is a pool whatever the
    // count, a separate one splits the context.
    assert_eq!(
        llama(&["-kvu"]),
        (Value::Null, json!(4), json!("shared_pool"))
    );
    assert_eq!(
        llama(&["--parallel", "8", "--kv-unified"]),
        (json!(8), json!(8), json!("shared_pool"))
    );
    assert_eq!(
        llama(&["--parallel", "8", "--kv-unified", "--no-kv-unified"]),
        (json!(8), json!(8), json!("split_evenly")),
        "the last switch wins"
    );
    assert_eq!(
        llama(&["-np", "4", "--no-kv-unified"]),
        (json!(4), json!(4), json!("split_evenly"))
    );
    assert_eq!(
        llama(&["-np", "4"]),
        (json!(4), json!(4), json!("split_evenly")),
        "a stated count with no switch is split"
    );
    // Without a positive count the server runs auto, and auto sets the unified cache after the
    // arguments are read: a switch that separates it is overridden.
    assert_eq!(
        llama(&["--no-kv-unified"]),
        (Value::Null, json!(4), json!("shared_pool"))
    );
    assert_eq!(
        llama(&["-np", "-1", "--no-kv-unified"]),
        (Value::Null, json!(4), json!("shared_pool"))
    );
    // `-np -1` is auto, and a count that is no number is no count.
    assert_eq!(
        llama(&["-np", "-1"]),
        (Value::Null, json!(4), json!("shared_pool"))
    );
}

#[test]
fn the_other_engines_publish_their_own_defaults_and_nothing_they_do_not_know() {
    // NInfer: one lane over one pool, or the lanes the launch asks for.
    assert_eq!(
        slots_of("ninfer-test", &[]),
        (Value::Null, json!(1), json!("shared_pool"))
    );
    assert_eq!(
        slots_of("ninfer-test", &["--max-concurrency", "4"]),
        (json!(4), json!(4), json!("shared_pool"))
    );
    // FreeToken runs four requests unless told otherwise; it states no slot count (its option is
    // no slot flag) and does not divide its context.
    assert_eq!(
        slots_of("freetoken-test", &[]),
        (Value::Null, json!(4), Value::Null)
    );
    assert_eq!(
        slots_of("freetoken-test", &["--max-running-requests", "8"]),
        (Value::Null, json!(8), Value::Null)
    );
    // vLLM's default depends on the host: no answer, also when the launch states a cap.
    assert_eq!(
        slots_of("vllm-test", &[]),
        (Value::Null, Value::Null, Value::Null)
    );
    assert_eq!(
        slots_of("vllm-test", &["--max-num-seqs", "8"]),
        (Value::Null, Value::Null, Value::Null)
    );
}

#[test]
fn a_row_whose_plan_does_not_resolve_publishes_the_shape_of_its_catalog_entry() {
    let temp = TempDir::new("supervisor");
    // NInfer refuses the llama.cpp `-c`, so the row has no plan; Strata names no pack, so it has none.
    let daemon = daemon(CATALOG, &temp, |config| {
        let ninfer = config
            .models
            .iter_mut()
            .find(|model| model.key == "ninfer-test")
            .unwrap();
        ninfer.args = strings(&["-c", "8", "--max-concurrency", "3"]);
    });
    let request = LaunchRequest {
        model: "ninfer-test".into(),
        preset: "balanced".into(),
        port: None,
        extra_args: Vec::new(),
    };
    assert!(
        LaunchPlan::resolve(
            &daemon.config_snapshot(),
            &daemon.engine_builds(),
            &request,
            LaunchRole::Preview
        )
        .is_err()
    );

    let ninfer = row(&daemon, "ninfer-test");

    assert_eq!(ninfer["parallel_slots"], 3);
    assert_eq!(ninfer["effective_slots"], 3);
    assert_eq!(ninfer["slot_policy"], "shared_pool");

    let temp = TempDir::new("supervisor");
    let pools = self::daemon(SLOTS_CATALOG, &temp, |_| {});
    let strata = row(&pools, "strata-single-test");
    assert_eq!(strata["parallel_slots"], 1);
    assert_eq!(strata["effective_slots"], 1);
    // The row states a count (`--batch 0`), so the policy of an engine that gives every slot the
    // whole context is published.
    assert_eq!(strata["slot_policy"], "replicated");
    let unified = row(&pools, "llama-unified-test");
    assert_eq!(
        (
            unified["effective_slots"].clone(),
            unified["slot_policy"].clone()
        ),
        (json!(4), json!("shared_pool"))
    );
}

#[test]
fn the_prompt_cache_decision_for_a_launch_without_np_is_unchanged() {
    let temp = TempDir::new("supervisor");
    let daemon = daemon(CATALOG, &temp, |_| {});
    let config = daemon.config_snapshot();
    let command = |extra: &[&str]| {
        let request = LaunchRequest {
            model: "llama-test".into(),
            preset: "balanced".into(),
            port: None,
            extra_args: strings(extra),
        };
        adapter(crate::backend_kind::BackendKind::LlamaCpp)
            .render(&crate::backends::adapter::RenderInput::of(
                crate::backends::adapter::ResolveInput {
                    config: &config,
                    model: config.resolve_model("llama-test").unwrap(),
                    request: &request,
                    build: &crate::backend_kind::engine::EngineBuild::static_for(
                        crate::backend_kind::BackendKind::LlamaCpp.spec(),
                    ),
                },
            ))
            .unwrap()
    };

    // Four slots are what the server will run, and the launch states none: it is not a pool by
    // count, but it is not one slot either, so hibernation exports no conversation of it and its
    // single-slot proof is never asked (WIN-218).
    let without = command(&[]);
    assert!(!crate::model_slots::launch_is_multi_slot(&without));
    let plan = LaunchPlan::from_built(
        &config,
        &daemon.engine_builds(),
        without,
        LaunchRole::Preview,
    );
    assert!(!plan.facts().single_slot);
    assert_eq!(plan.facts().slots.parallel_slots, None);
    assert_eq!(plan.facts().shape.effective_slots, Some(4));

    let pooled = command(&["--parallel", "2"]);
    assert!(crate::model_slots::launch_is_multi_slot(&pooled));
}
