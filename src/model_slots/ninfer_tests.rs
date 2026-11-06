//! NInfer as a worker-pool backend: how its slot count and shared KV pool read, that a pool
//! entry states them, and that a multi-lane launch never reaches the single-slot machinery.
//!
//! No GPU and no daemon; the entries come from the synthetic `tests/fixtures/slots-catalog.toml`.
//! The llama.cpp and Strata rows are pinned here only as a control (`src/model_slots/mod.rs` holds
//! their own tests).

use crate::backend_kind::BackendKind;
use crate::backend_kind::capabilities::{
    DISABLES_MTP_DRAFTING, DISABLES_PROMPT_CACHE, DefaultSlots, Overload, ParallelSlotsCapability,
    SlotContext,
};
use crate::config::{Config, parse_config};
use crate::hibernation::{Hibernation, RememberedTarget, RestoreMode};
use crate::model_slots::tests::{FIXTURE, args, entry, fixture, launch};
use crate::model_slots::{
    ModelSlots, derive, for_model, is_worker_pool_entry, launch_is_multi_slot, worker_pool_problems,
};
use crate::sync::LockExt;
use crate::testkit::TempDir;
use crate::testkit::backend::isolate_cache_dirs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const POOL: &str = "ninfer-pool-test";
const LLAMA_POOL: &str = "llama-pool-test";

fn ninfer(context: u32, items: &[&str]) -> ModelSlots {
    derive(BackendKind::NInfer, context, &args(items))
}

fn slots(parallel_slots: u32, slot_context: u32) -> ModelSlots {
    ModelSlots {
        parallel_slots: Some(parallel_slots),
        slot_context: Some(slot_context),
    }
}

fn has_pair(items: &[String], option: &str, value: &str) -> bool {
    items
        .windows(2)
        .any(|pair| pair[0] == option && pair[1] == value)
}

/// The fixture with the NInfer pool narrowed to one lane.
fn one_lane_fixture() -> Config {
    parse_config(&FIXTURE.replace(r#""--max-concurrency", "4""#, r#""--max-concurrency", "1""#))
        .unwrap()
}

// ---------------------------------------------------------------------------------------------
// The capability
// ---------------------------------------------------------------------------------------------

#[test]
fn each_backend_declares_its_slot_flags_in_one_place() {
    let flags = |kind: BackendKind| kind.capabilities().parallel_slots;
    assert_eq!(
        flags(BackendKind::LlamaCpp),
        Some(ParallelSlotsCapability {
            flags: &["--parallel", "-np"],
            single_slot_value: 1,
            max_slots: None,
            default_when_absent: Some(DefaultSlots {
                count: 4,
                forces_unified_kv: true
            }),
            pin: true,
            overload: Overload::Queue,
            disables: &[DISABLES_PROMPT_CACHE],
        })
    );
    // Both Strata kinds run the engine's `--batch`, whose limit is eight; the main line also
    // loses the prompt cache and MTP drafting in batch slots, PolyStrata has neither.
    assert_eq!(
        flags(BackendKind::Strata),
        Some(ParallelSlotsCapability {
            flags: &["--batch", "--slots"],
            single_slot_value: 0,
            max_slots: Some(8),
            default_when_absent: None,
            pin: false,
            overload: Overload::Bounded,
            disables: &[DISABLES_PROMPT_CACHE, DISABLES_MTP_DRAFTING],
        })
    );
    assert_eq!(
        flags(BackendKind::PolyStrata),
        Some(ParallelSlotsCapability {
            flags: &["--batch", "--slots"],
            single_slot_value: 0,
            max_slots: Some(8),
            default_when_absent: None,
            pin: false,
            overload: Overload::Bounded,
            disables: &[],
        })
    );
    assert_eq!(
        flags(BackendKind::NInfer),
        Some(ParallelSlotsCapability {
            flags: &["--max-concurrency"],
            single_slot_value: 1,
            max_slots: Some(8),
            default_when_absent: Some(DefaultSlots {
                count: 1,
                forces_unified_kv: false
            }),
            pin: false,
            overload: Overload::Reject429,
            disables: &[],
        })
    );
    assert_eq!(flags(BackendKind::Vllm), None);
    assert_eq!(flags(BackendKind::FreeToken), None);

    assert_eq!(
        BackendKind::NInfer.capabilities().slot_context,
        SlotContext::SharedPool {
            pool_flags: &["--kv-capacity"],
            request_limit_flags: &["--max-context"],
        }
    );
    // Knowing the slot count is not owning a single-slot snapshot: only llama.cpp and Strata
    // save a slot, and NInfer neither saves one nor caches prompts.
    for (kind, native) in [
        (BackendKind::LlamaCpp, true),
        (BackendKind::Strata, true),
        (BackendKind::NInfer, false),
        (BackendKind::Vllm, false),
        (BackendKind::FreeToken, false),
    ] {
        assert_eq!(kind.capabilities().conversation_cache, native, "{kind:?}");
    }
    assert!(!BackendKind::NInfer.capabilities().prompt_cache);
}

#[test]
fn a_numeric_pool_is_divided_by_the_slots() {
    assert_eq!(
        ninfer(
            65_536,
            &["--max-concurrency", "4", "--kv-capacity", "262144"]
        ),
        slots(4, 65_536)
    );
    assert_eq!(
        ninfer(
            32_768,
            &["--max-concurrency", "8", "--kv-capacity", "262144"]
        ),
        slots(8, 32_768)
    );
    // The pool, not the per-request limit, sets the share: 131,072 shared by 8 is 16,384.
    assert_eq!(
        ninfer(
            65_536,
            &["--max-concurrency", "8", "--kv-capacity", "131072"]
        ),
        slots(8, 16_384)
    );
    // The plain division, rounded down.
    assert_eq!(
        ninfer(
            65_536,
            &["--max-concurrency", "3", "--kv-capacity", "100000"]
        )
        .slot_context,
        Some(33_333)
    );
}

#[test]
fn a_share_never_exceeds_the_per_request_limit() {
    // 262,144 / 2 = 131,072, but a request stops at 32,768.
    assert_eq!(
        ninfer(
            32_768,
            &["--max-concurrency", "2", "--kv-capacity", "262144"]
        ),
        slots(2, 32_768)
    );
    // A stated limit beats the entry's own context, in either direction.
    assert_eq!(
        ninfer(
            262_144,
            &[
                "--max-concurrency",
                "4",
                "--max-context",
                "16384",
                "--kv-capacity",
                "262144"
            ]
        )
        .slot_context,
        Some(16_384)
    );
    assert_eq!(
        ninfer(
            4_096,
            &[
                "--max-concurrency",
                "4",
                "--max-context=65536",
                "--kv-capacity=262144"
            ]
        )
        .slot_context,
        Some(65_536)
    );
}

#[test]
fn an_absent_pool_is_as_large_as_the_request_limit() {
    // Omitting `--kv-capacity` means the pool is as large as `--max-context`, so 4 slots get a
    // quarter of it.
    assert_eq!(
        ninfer(65_536, &["--max-concurrency", "4"]),
        slots(4, 16_384)
    );
    assert_eq!(
        ninfer(
            200_000,
            &["--max-concurrency", "4", "--max-context", "40000"]
        ),
        slots(4, 10_000)
    );
}

#[test]
fn an_auto_or_unusable_pool_leaves_the_slot_context_unknown() {
    for pool in [
        &["--kv-capacity", "auto"][..],
        &["--kv-capacity=auto"][..],
        &["--kv-capacity", "lots"][..],
        &["--kv-capacity", "0"][..],
        &["--kv-capacity", "-1"][..],
        &["--kv-capacity"][..],
    ] {
        let mut launch = vec!["--max-concurrency", "8"];
        launch.extend_from_slice(pool);
        let derived = ninfer(32_768, &launch);
        // `auto` sizes the pool from free VRAM at start, so the share is not knowable; the slot
        // count still is.
        assert_eq!(derived.parallel_slots, Some(8), "{pool:?}");
        assert_eq!(derived.slot_context, None, "{pool:?}");
    }
    // An unusable per-request limit is just as unknown.
    assert_eq!(
        ninfer(32_768, &["--max-concurrency", "8", "--max-context", "big"]).slot_context,
        None
    );
}

#[test]
fn the_last_flag_wins_in_either_spelling() {
    assert_eq!(
        ninfer(
            65_536,
            &[
                "--max-concurrency",
                "2",
                "--kv-capacity",
                "99999",
                "--max-concurrency=4",
                "--kv-capacity=auto",
                "--kv-capacity",
                "262144"
            ]
        ),
        slots(4, 65_536)
    );
    assert_eq!(
        ninfer(65_536, &["--kv-capacity", "262144", "--max-concurrency=8"]),
        slots(8, 32_768)
    );
}

#[test]
fn one_lane_keeps_the_pool_up_to_the_limit() {
    // One lane and no pool flag: the lane owns the whole request limit.
    assert_eq!(
        ninfer(
            262_144,
            &["--max-concurrency", "1", "--prefill-chunk", "4096"]
        ),
        slots(1, 262_144)
    );
    // One lane and a pool the size of the context.
    assert_eq!(
        ninfer(
            32_768,
            &["--max-concurrency", "1", "--kv-capacity", "32768"]
        ),
        slots(1, 32_768)
    );
    // One lane over a larger pool still stops at the request limit.
    assert_eq!(
        ninfer(
            32_768,
            &["--max-concurrency", "1", "--kv-capacity", "262144"]
        )
        .slot_context,
        Some(32_768)
    );
    // `auto` is unknown for one lane too, unlike llama.cpp where the one slot owns `-c`.
    assert_eq!(
        ninfer(32_768, &["--max-concurrency", "1", "--kv-capacity", "auto"]),
        ModelSlots {
            parallel_slots: Some(1),
            slot_context: None
        }
    );
}

#[test]
fn ninfer_states_slots_only_for_a_positive_explicit_count() {
    for launch in [
        &[][..],
        &["--max-concurrency"][..],
        &["--max-concurrency", "auto"][..],
        &["--max-concurrency", "0"][..],
        &["--max-concurrency", "-2"][..],
        // llama.cpp's and Strata's spellings mean nothing to NInfer.
        &[
            "--parallel",
            "8",
            "-np",
            "8",
            "--batch",
            "8",
            "--slots",
            "8",
        ][..],
        &["--kv-capacity", "262144"][..],
    ] {
        assert_eq!(ninfer(65_536, launch), ModelSlots::default(), "{launch:?}");
    }
}

#[test]
fn llama_cpp_and_strata_rows_are_unchanged() {
    let llama = |context: u32, items: &[&str]| derive(BackendKind::LlamaCpp, context, &args(items));
    assert_eq!(llama(614_400, &["--parallel", "8"]), slots(8, 76_800));
    // NInfer's pool flags mean nothing to llama.cpp, and its own pooled switch still wins.
    assert_eq!(
        llama(
            614_400,
            &[
                "--parallel",
                "8",
                "--kv-capacity",
                "1",
                "--max-concurrency",
                "2"
            ]
        ),
        slots(8, 76_800)
    );
    assert_eq!(
        llama(262_144, &["-np", "4", "--kv-unified"]),
        ModelSlots {
            parallel_slots: Some(4),
            slot_context: None
        }
    );
    assert_eq!(llama(131_072, &["--parallel", "1"]), slots(1, 131_072));

    let strata = |items: &[&str]| derive(BackendKind::Strata, 262_144, &args(items));
    assert_eq!(strata(&["--batch", "0"]), slots(1, 262_144));
    // Every Strata slot has the whole context.
    assert_eq!(strata(&["--slots", "4"]), slots(4, 262_144));
    assert_eq!(strata(&["--kv", "int8"]), ModelSlots::default());
}

// ---------------------------------------------------------------------------------------------
// The worker-pool rule on an NInfer entry
// ---------------------------------------------------------------------------------------------

const GOOD: &str = r#"
[settings]
default_model = "pool"
fallback_model = "pool"
default_preset = "balanced"
default_port = 18081
model_dir = "/nonexistent"

[backends.ninfer]
kind = "ninfer"
program = "/bin/true"

[presets.balanced]
args = []

[[models]]
key = "pool"
file = "pool.ninfer"
alias = "pool"
purpose = "test"
context = 32768
quant = "NVFP4"
kv = "NVFP4"
backend = "NInfer"
backend_kind = "ninfer"
backend_runtime = "ninfer"
hint = "test"
preferred_roles = ["swarm"]
prompt_cache = false
args = ["--max-concurrency", "4", "--kv-capacity", "131072", "--kv-dtype", "nvfp4"]
"#;

fn problems_after(edit: impl Fn(&str) -> String) -> Vec<String> {
    let config = parse_config(&edit(GOOD)).unwrap();
    assert_eq!(config.models[0].backend_kind(), BackendKind::NInfer);
    worker_pool_problems(&config, &config.models[0])
}

#[test]
fn the_worker_pool_rule_holds_an_ninfer_entry_to_the_same_standard() {
    assert_eq!(problems_after(str::to_string), Vec::<String>::new());

    let none = problems_after(|good| good.replace("\"--max-concurrency\", \"4\", ", ""));
    assert_eq!(none.len(), 1, "{none:?}");
    assert!(none[0].contains("not explicit"), "{none:?}");

    // llama.cpp's flag is no slot count for NInfer.
    let wrong_flag = problems_after(|good| good.replace("--max-concurrency", "--parallel"));
    assert_eq!(wrong_flag.len(), 1, "{wrong_flag:?}");
    assert!(wrong_flag[0].contains("not explicit"), "{wrong_flag:?}");

    let one = problems_after(|good| good.replace("\"4\"", "\"1\""));
    assert_eq!(one.len(), 1, "{one:?}");
    assert!(one[0].contains("at least 2"), "{one:?}");

    // NInfer accepts 1..=8 lanes; the catalog rule names the limit instead of failing at launch.
    let eight = problems_after(|good| good.replace("\"4\"", "\"8\""));
    assert_eq!(eight, Vec::<String>::new());
    let nine = problems_after(|good| good.replace("\"4\"", "\"9\""));
    assert_eq!(nine.len(), 1, "{nine:?}");
    assert!(nine[0].contains("at most 8"), "{nine:?}");

    // `auto` is a legitimate pool: the share is unknown, the entry is still a pool.
    let auto = problems_after(|good| good.replace("\"131072\"", "\"auto\""));
    assert_eq!(auto, Vec::<String>::new());

    for cache in ["prompt_cache = true", ""] {
        let cached = problems_after(|good| good.replace("prompt_cache = false", cache));
        assert_eq!(cached, ["prompt_cache must be false"], "{cache:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// The fixture entry
// ---------------------------------------------------------------------------------------------

#[test]
fn the_fixture_has_an_ninfer_pool_that_passes_the_rule() {
    let config = fixture();
    let model = entry(&config, POOL);
    assert_eq!(model.backend_kind(), BackendKind::NInfer);
    assert!(is_worker_pool_entry(&model));
    assert_eq!(model.preferred_roles, ["swarm"]);
    assert_eq!(model.prompt_cache, Some(false));
    assert_eq!(model.context, 32_768);
    assert_eq!(worker_pool_problems(&config, &model), Vec::<String>::new());
    // The share is the shared pool over the lanes (262,144 / 4 = 65,536), capped at the
    // entry's own request limit.
    assert_eq!(for_model(&config, &model), slots(4, 32_768));
    assert!(has_pair(&model.args, "--max-concurrency", "4"));
    assert!(has_pair(&model.args, "--kv-capacity", "262144"));
}

#[test]
fn models_rows_show_the_ninfer_slots_and_leave_the_others_alone() {
    let value = |config: &Config| -> serde_json::Value {
        let supervisor = crate::supervisor::Supervisor::new(config.clone(), None);
        serde_json::from_str(&supervisor.models_json()).unwrap()
    };
    let config = fixture();
    let value = value(&config);
    let rows = value["models"].as_array().unwrap();
    assert_eq!(rows.len(), config.models.len());
    let row = |key: &str| {
        rows.iter()
            .find(|row| row["key"] == key)
            .unwrap_or_else(|| panic!("row {key}"))
    };

    let pool = row(POOL);
    assert_eq!(pool["parallel_slots"], 4);
    assert_eq!(pool["slot_context"], 32_768);
    assert_eq!(pool["context"], 32_768);
    assert_eq!(pool["backend_kind"], "ninfer");
    assert_eq!(pool["preferred_roles"], serde_json::json!(["swarm"]));
    // The llama.cpp rows are as they were.
    let llama = row(LLAMA_POOL);
    assert_eq!(llama["parallel_slots"], 4);
    assert_eq!(llama["slot_context"], 16_384);
    assert_eq!(llama["context"], 65_536);

    // An ordinary one-lane NInfer entry states it: one slot, the whole context.
    let single = one_lane_fixture();
    let single = value_of(&single);
    let single = single["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == POOL)
        .unwrap()
        .clone();
    assert_eq!(single["parallel_slots"], 1);
    assert_eq!(single["slot_context"], 32_768);

    // An engine that states no slot count still publishes null, not a guess.
    let unstated = parse_config(&FIXTURE.replace(
        r#"args = ["--max-concurrency", "4", "--kv-capacity", "262144"]"#,
        "args = []",
    ))
    .unwrap();
    let unstated = value_of(&unstated);
    let unstated = unstated["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == POOL)
        .unwrap()
        .clone();
    assert!(unstated["parallel_slots"].is_null(), "{unstated}");
    assert!(unstated["slot_context"].is_null(), "{unstated}");
}

fn value_of(config: &Config) -> serde_json::Value {
    let supervisor = crate::supervisor::Supervisor::new(config.clone(), None);
    serde_json::from_str(&supervisor.models_json()).unwrap()
}

// ---------------------------------------------------------------------------------------------
// The launch
// ---------------------------------------------------------------------------------------------

#[test]
fn the_launch_carries_the_pool_and_is_multi_slot() {
    let config = fixture();
    let command = launch(&config, POOL);
    assert_eq!(command.backend, BackendKind::NInfer);
    assert!(has_pair(&command.args, "--max-context", "32768"));
    assert!(has_pair(&command.args, "--kv-capacity", "262144"));
    assert!(has_pair(&command.args, "--max-concurrency", "4"));
    // The built launch states the same slots the catalog row does.
    assert_eq!(derive(command.backend, 0, &command.args), slots(4, 32_768));
    assert!(launch_is_multi_slot(&command));
    // The control: a one-lane launch is not a pool.
    assert!(!launch_is_multi_slot(&launch(&one_lane_fixture(), POOL)));
}

/// A multi-lane NInfer launch must not be handed a snapshot or a cache that only works for one
/// request, and Inference Brain must not serialise its requests.
#[test]
fn an_ninfer_pool_gets_no_snapshot_no_cache_and_admits_every_lane() {
    let temp = TempDir::new("model-slots-ninfer");
    let mut config = fixture();
    isolate_cache_dirs(&mut config, &temp);
    let model = entry(&config, POOL);
    let command = launch(&config, POOL);
    assert!(!command.args.iter().any(|arg| arg == "--slot-save-path"));
    // Neither the slot-save prompt cache nor the conversation snapshots apply: the backend
    // declares neither, whatever the launch says.
    assert!(!config.prompt_cache_enabled(&model));
    let cache = crate::prompt_cache::prepare_conversations(
        config.prompt_cache_settings(),
        &crate::testkit::plan_of(&command),
    );
    assert!(!cache.conversation_supported());
    let capabilities = command.backend.capabilities();
    assert!(!capabilities.conversation_cache);
    assert!(!capabilities.prompt_cache);

    // What `remember_hibernation_launch` records for a backend without a native cache.
    let restore_mode = if capabilities.conversation_cache {
        RestoreMode::UnavailableNativeCache
    } else {
        RestoreMode::ColdReload
    };
    let clock = Arc::new(Mutex::new(Duration::ZERO));
    let read = clock;
    let admission = Hibernation::with_clock(
        crate::hibernation_policy::HibernationPolicy {
            enabled: true,
            ..Default::default()
        },
        Arc::new(move || *read.lock_recover()),
    );
    admission.loaded(RememberedTarget {
        command: command.clone(),
        preset: "balanced".into(),
        mode: None,
        public_port: command.port,
        restore_mode,
    });
    let lanes = 4;
    let mut held = Vec::new();
    for index in 0..lanes {
        let mut permit = admission.admit(command.port).unwrap();
        assert!(
            permit.try_start().unwrap().is_some(),
            "permit {index} of {lanes} was held back"
        );
        held.push(permit);
    }
    assert_eq!(admission.snapshot()["running_requests"], lanes);
    assert_eq!(admission.snapshot()["restore_mode"], "cold_reload");
}
