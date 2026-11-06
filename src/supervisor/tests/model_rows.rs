//! The rows of `GET /models` that are read off the launch plan of the default preset: the slot
//! and offload facts, and the VRAM estimate that rests on them.

use super::*;
use crate::config::Config;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::model_slots::ModelSlots;
use crate::testkit::backend::isolate_cache_dirs;

const MIB: u64 = 1_048_576;

/// A daemon over `catalog` with a weights file of `weights_mib` MiB (sparse, so the size costs
/// nothing) for every model that has one, after `edit` has changed the catalog.
pub(super) fn daemon_over(
    catalog: &str,
    temp: &TempDir,
    weights_mib: u64,
    edit: impl FnOnce(&mut Config),
) -> Supervisor {
    let mut config = crate::config::parse_config(catalog).expect("parse the fixture catalog");
    isolate_cache_dirs(&mut config, temp);
    config.settings.model_dir = temp.join("models");
    fs::create_dir_all(&config.settings.model_dir).unwrap();
    for model in config
        .models
        .iter()
        .filter(|model| model.model_ref.is_none())
    {
        let weights = fs::File::create(config.settings.model_dir.join(&model.file)).unwrap();
        weights.set_len(weights_mib * MIB).unwrap();
    }
    edit(&mut config);
    Supervisor::new(config, None)
}

pub(super) fn catalog_daemon(temp: &TempDir, edit: impl FnOnce(&mut Config)) -> Supervisor {
    daemon_over(
        include_str!("../../../tests/fixtures/catalog.toml"),
        temp,
        1_024,
        edit,
    )
}

pub(super) fn args(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

pub(super) fn model_mut<'a>(
    config: &'a mut Config,
    key: &str,
) -> &'a mut crate::config::ModelConfig {
    config
        .models
        .iter_mut()
        .find(|model| model.key == key)
        .expect("the fixture catalog has the model")
}

pub(super) fn rows_of(supervisor: &Supervisor) -> Vec<serde_json::Value> {
    let value: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
    value["models"].as_array().unwrap().clone()
}

pub(super) fn row_of(supervisor: &Supervisor, key: &str) -> serde_json::Value {
    rows_of(supervisor)
        .into_iter()
        .find(|row| row["key"] == key)
        .expect("the daemon lists the model")
}

#[test]
fn models_row_publishes_the_estimate_from_the_plan() {
    let temp = TempDir::new("supervisor");
    let daemon = catalog_daemon(&temp, |config| {
        // Every layer on the card and auto-fit off: the launch keeps the weights in VRAM.
        model_mut(config, "llama-test").args = args(&["-ngl", "99", "-fit", "off"]);
    });

    // llama.cpp: 1024 MiB of weights + 2048 + 153600 tokens of context / 64 = 2400 MiB of KV.
    assert_eq!(
        row_of(&daemon, "llama-test")["vram_estimate_mib"],
        1_024 + 2_048 + 2_400
    );
    // NInfer: nothing offloads. 1024 + 2048 + 4096 / 64.
    assert_eq!(
        row_of(&daemon, "ninfer-test")["vram_estimate_mib"],
        1_024 + 2_048 + 64
    );
    // vLLM fetches its weights itself: no file, no size. FreeToken streams its experts.
    for key in ["vllm-test", "freetoken-test"] {
        assert!(row_of(&daemon, key)["vram_estimate_mib"].is_null(), "{key}");
    }

    // The default preset puts part of the layers in system RAM: the launch, not the entry,
    // offloads, and the row has no estimate. The entry states no layer count and turns auto-fit
    // off, so alone it keeps every weight on the card.
    let temp = TempDir::new("supervisor");
    let offloading = catalog_daemon(&temp, |config| {
        model_mut(config, "llama-test").args = args(&["-fit", "off"]);
        config
            .presets
            .insert("balanced".into(), args(&["-ngl", "20"]));
    });
    let llama = row_of(&offloading, "llama-test");
    assert_eq!(llama["offloads_weights"], true);
    assert!(llama["vram_estimate_mib"].is_null(), "{llama}");
    // The other rows have weights in VRAM and keep their estimate.
    assert!(row_of(&offloading, "ninfer-test")["vram_estimate_mib"].is_u64());
}

#[test]
fn models_row_facts_follow_the_default_preset_launch() {
    // The fixture default preset states nothing: every row is what its own arguments say.
    let temp = TempDir::new("supervisor");
    let plain = catalog_daemon(&temp, |_| {});
    let config = plain.config.clone();
    for row in rows_of(&plain) {
        let model = config.model(row["key"].as_str().unwrap()).unwrap();
        let slots = crate::model_slots::for_model(&config, model);
        let offloads = crate::model_profile::offloads_weights(model.backend_kind(), &model.args);
        assert_eq!(row["offloads_weights"], offloads, "{row}");
        assert_eq!(
            row["parallel_slots"],
            serde_json::json!(slots.parallel_slots)
        );
        assert_eq!(row["slot_context"], serde_json::json!(slots.slot_context));
    }

    // A default preset that offloads layers makes the launch offload, though the entry's own
    // arguments keep every weight on the card. Its slot flags are the launch's as well.
    let temp = TempDir::new("supervisor");
    let preset = catalog_daemon(&temp, |config| {
        model_mut(config, "llama-test").args = args(&["-ngl", "99", "-fit", "off"]);
        config
            .presets
            .insert("balanced".into(), args(&["-ngl", "20", "--parallel", "2"]));
    });
    let llama = row_of(&preset, "llama-test");
    assert_eq!(llama["offloads_weights"], true, "{llama}");
    assert!(llama["vram_estimate_mib"].is_null(), "{llama}");
    assert_eq!(llama["parallel_slots"], 2);
    assert_eq!(llama["slot_context"], 76_800);
    // A backend that has no layers to offload is not moved by the same preset.
    assert_eq!(row_of(&preset, "ninfer-test")["offloads_weights"], false);
}

/// The `offloads_weights` of `llama-test`, `ninfer-test` and `vllm-test` with the llama row
/// stating `row_args` and the default preset `preset_args`.
fn offloads_with(row_args: &[&str], preset_args: &[&str]) -> [serde_json::Value; 3] {
    let temp = TempDir::new("supervisor");
    let daemon = catalog_daemon(&temp, |config| {
        model_mut(config, "llama-test").args = args(row_args);
        config.presets.insert("balanced".into(), args(preset_args));
    });
    ["llama-test", "ninfer-test", "vllm-test"]
        .map(|key| row_of(&daemon, key)["offloads_weights"].clone())
}

#[test]
fn the_last_layer_count_of_the_row_and_the_preset_decides_whether_a_row_offloads() {
    // The catalog writes `-ngl 99` for "every layer"; the preset's count comes after the row's
    // and is the one the server applies, whichever way it points.
    assert_eq!(offloads_with(&["-ngl", "99"], &["-ngl", "20"])[0], true);
    assert_eq!(offloads_with(&["-ngl", "20"], &["-ngl", "99"])[0], false);
    // A row that repeats `-ngl` itself, and a repeated `-fit`.
    assert_eq!(offloads_with(&["-ngl", "99", "-ngl", "20"], &[])[0], true);
    assert_eq!(
        offloads_with(&["-fit", "on", "-fit", "off"], &["-ngl", "99"])[0],
        false
    );
    // The explicit options do not depend on order, and reach every backend that passes the
    // preset on: NInfer follows, vLLM drops the preset's arguments but its context.
    let [llama, ninfer, vllm] = offloads_with(&["-ngl", "99"], &["--cpu-moe"]);
    assert_eq!(llama, true, "llama.cpp");
    assert_eq!(ninfer, true, "NInfer");
    assert_eq!(vllm, false, "vLLM");
}

#[test]
fn an_unresolvable_row_keeps_its_old_slot_facts() {
    let temp = TempDir::new("supervisor");
    let daemon = daemon_over(
        include_str!("../../../tests/fixtures/slots-catalog.toml"),
        &temp,
        1_024,
        |config| {
            // A runtime the catalog does not define: the adapter cannot find a program, so the
            // entry has no plan, whatever else changes in how backends accept arguments.
            let model = model_mut(config, "llama-pool-test");
            model.backend_runtime = "no-such-runtime".into();
            model.args = args(&["--parallel", "4", "-ngl", "99"]);
            // The preset would offload, if the launch resolved.
            config
                .presets
                .insert("balanced".into(), args(&["--cpu-moe"]));
        },
    );
    let request = crate::launch::LaunchRequest {
        model: "llama-pool-test".into(),
        preset: "balanced".into(),
        port: None,
        extra_args: Vec::new(),
    };
    let plan = LaunchPlan::resolve(
        &daemon.config,
        &daemon.engine_builds(),
        &request,
        LaunchRole::Preview,
    );
    assert!(plan.is_err(), "the row must not resolve for this test");

    let row = row_of(&daemon, "llama-pool-test");
    let model = daemon.config.model("llama-pool-test").unwrap();
    let old = crate::model_slots::for_model(&daemon.config, model);
    assert_eq!(
        old,
        ModelSlots {
            parallel_slots: Some(4),
            slot_context: Some(16_384),
        }
    );
    assert_eq!(row["parallel_slots"], 4);
    assert_eq!(row["slot_context"], 16_384);
    // The entry's own arguments, as before: the preset is part of a launch that does not exist.
    assert_eq!(row["offloads_weights"], false);
    assert!(row["vram_estimate_mib"].is_u64(), "{row}");

    // A row that resolves, on the same daemon, reads the preset.
    assert_eq!(
        row_of(&daemon, "llama-unified-test")["offloads_weights"],
        true
    );
}

/// The typed parts a row hands the control plane for its `fit` (T-09G), read off the supervisor's
/// snapshot: they are no wire field, so the served JSON cannot show them.
fn parts_of(supervisor: &Supervisor, key: &str) -> crate::protocol::models::FitSplitDto {
    supervisor
        .control_snapshot()
        .models
        .models
        .into_iter()
        .find(|row| row.key == key)
        .and_then(|row| row.fit_launch.map(|launch| launch.split))
        .expect("the row has parts to judge")
}

#[test]
fn a_sized_kv_pool_is_what_the_row_estimates_and_places() {
    // NInfer over four slots drawing on a pool of 524288 tokens: the preflight sizes the cache by
    // the pool (8192 MiB), and so does the row. The catalog's `context` of 65536 tokens would say
    // 1024 MiB and make a row fit that the preflight warns of.
    let temp = TempDir::new("supervisor");
    let daemon = catalog_daemon(&temp, |config| {
        let ninfer = model_mut(config, "ninfer-test");
        ninfer.context = 65_536;
        ninfer.args = args(&[
            "--max-concurrency",
            "4",
            "--kv-capacity",
            "524288",
            "--max-context",
            "65536",
        ]);
    });

    assert_eq!(
        row_of(&daemon, "ninfer-test")["vram_estimate_mib"],
        1_024 + 2_048 + 8_192
    );
    let parts = parts_of(&daemon, "ninfer-test");
    assert_eq!(parts.kv_mib, Some(8_192));
    assert_eq!(parts.weights_gpu_mib, Some(1_024));
    assert_eq!(parts.overhead_mib, Some(2_048));
}

#[test]
fn a_row_with_no_plan_estimates_and_places_by_the_catalogs_context() {
    let temp = TempDir::new("supervisor");
    let daemon = daemon_over(
        include_str!("../../../tests/fixtures/slots-catalog.toml"),
        &temp,
        1_024,
        |config| {
            let model = model_mut(config, "llama-pool-test");
            model.backend_runtime = "no-such-runtime".into();
            model.args = args(&["-ngl", "99"]);
        },
    );
    let model = daemon.config.model("llama-pool-test").unwrap();
    let kv = u64::from(model.context) / 64;

    assert_eq!(
        row_of(&daemon, "llama-pool-test")["vram_estimate_mib"],
        1_024 + 2_048 + kv
    );
    assert_eq!(parts_of(&daemon, "llama-pool-test").kv_mib, Some(kv));
}

#[test]
fn a_row_says_whether_a_stop_of_its_model_saves_the_prompt_cache() {
    // the desktop's "Stopping" state claims a save from this flag alone: it is the one place that
    // decides it (`Config::prompt_cache_enabled`), and it is read off the same three facts
    let temp = TempDir::new("supervisor");
    let daemon = catalog_daemon(&temp, |config| {
        config.settings.prompt_cache = true;
        model_mut(config, "freetoken-test").prompt_cache = Some(true);
    });
    assert_eq!(
        row_of(&daemon, "llama-test")["prompt_cache_enabled"],
        true,
        "the setting is on, the row does not refuse, and llama.cpp can save a slot"
    );
    assert_eq!(
        row_of(&daemon, "vllm-test")["prompt_cache_enabled"],
        false,
        "vLLM has no native exporter: the setting alone does not make a save"
    );
    assert_eq!(
        row_of(&daemon, "freetoken-test")["prompt_cache_enabled"],
        false,
        "and neither does the row's own consent"
    );

    let refused = catalog_daemon(&temp, |config| {
        config.settings.prompt_cache = true;
        model_mut(config, "llama-test").prompt_cache = Some(false);
    });
    assert_eq!(
        row_of(&refused, "llama-test")["prompt_cache_enabled"],
        false,
        "the row's refusal wins over the setting"
    );

    let off = catalog_daemon(&temp, |config| {
        config.settings.prompt_cache = false;
    });
    assert_eq!(
        row_of(&off, "llama-test")["prompt_cache_enabled"],
        false,
        "with the prompt cache off in the catalog, nothing is captured on shutdown"
    );
}
