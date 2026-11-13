//! llama.cpp renders the typed knobs of a row (Task 31): an unedited v1 row renders the bytes it
//! always did, a lifted row renders the same launch (the same arguments up to the spelling the
//! typed form fixes), a raw argument that states a typed field counts, the rules of the engine
//! are warnings on the raw arguments and refusals on typed knobs, and an engine with no option for
//! a typed knob says so.

use super::adapter_resolution::through_the_registry;
use super::{Build, all_cases_with, assert_pinned, catalog, model_mut, request, strings};
use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::{EngineBuild, EngineSpec};
use crate::backend_kind::knobs::{Knob, ValueRule};
use crate::backends::adapter::{RenderInput, ResolveInput, adapter};
use crate::backends::builds::EngineBuilds;
use crate::config::schema_v2::{
    KvPair, KvPrecision, Sampling, SlotPolicy, Vision, VisionProjector,
};
use crate::config::{Config, ModelConfig, Profile};
use crate::launch::argv::{last_option_value, split_options};
use crate::launch::knobs::{KnobSource, PrecedenceNote, RowKeys, read_source};
use crate::launch::lift::{KnobEdit, LiftError, LiftResult, lift};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use crate::launcher::build_command;
use crate::launcher::identity::{PlanIn, identity_diff};
use crate::testkit::TempDir;
use serde_json::Value;

const HARNESS_CATALOG: &str = include_str!("../../../tests/fixtures/harness/catalog.toml");
const HARNESS_OVERLAY: &str = include_str!("../../../tests/fixtures/harness/overlay.toml");
const HARNESS_CASES: &str = include_str!("../../../tests/fixtures/harness/cases.json");
const HARNESS_SNAPSHOT: &str = include_str!("../../../tests/fixtures/harness/snapshot.json");

const KEY: &str = "llama-test";

fn llama_spec() -> &'static EngineSpec {
    BackendKind::LlamaCpp.spec()
}

/// The catalog the launch harness runs `ib dry-run` against, with its machine overlay.
pub(super) fn harness_config(root: &TempDir) -> Config {
    let catalog = root.write("harness.models.toml", HARNESS_CATALOG);
    let overlay = root.write("harness.local.toml", HARNESS_OVERLAY);
    Config::load_with_env(&catalog, |name| {
        (name == "INFERENCE_BRAIN_LOCAL_CONFIG").then(|| overlay.clone().into_os_string())
    })
    .unwrap()
}

pub(super) fn plan_of(config: &Config, request: &LaunchRequest) -> Result<LaunchPlan, LaunchError> {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        request,
        LaunchRole::Preview,
    )
}

/// The fixture catalog with the llama row `KEY` given `args`, `profile` and `context`.
fn row_config(root: &TempDir, args: &[&str], profile: Option<Profile>, context: u32) -> Config {
    let mut config = catalog(root);
    let model = model_mut(&mut config, KEY);
    model.args = strings(args);
    model.profile = profile;
    model.context = context;
    config
}

fn launch(config: &Config, preset: &str, extra: &[&str]) -> Result<LaunchCommand, LaunchError> {
    build_command(config, &request(KEY, preset, None, extra))
}

/// The value of the option `name` the last time the command states it.
fn last(command: &LaunchCommand, name: &str) -> Option<String> {
    last_option_value(&command.args, &[name])
}

/// Every case of the launch harness whose model runs on `kind`, rendered through the registry,
/// against the snapshot taken before the typed render existed: the same arguments in the same
/// order and the same environment. Exactly `expected` of them must have been seen.
pub(super) fn assert_harness_unchanged(config: &Config, kind: BackendKind, expected: usize) {
    let cases: Vec<Value> = serde_json::from_str(HARNESS_CASES).unwrap();
    let snapshot: Vec<Value> = serde_json::from_str(HARNESS_SNAPSHOT).unwrap();
    let mut checked = 0;
    for case in &cases {
        let model = config
            .resolve_model(case["model"].as_str().unwrap())
            .unwrap();
        if model.backend_kind() != kind {
            continue;
        }
        let asked = LaunchRequest {
            model: model.key.clone(),
            preset: case["preset"].as_str().unwrap_or("balanced").to_owned(),
            port: case["port"]
                .as_u64()
                .map(|port| crate::units::Port::from(u16::try_from(port).unwrap())),
            extra_args: case["extra_args"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .map(|arg| arg.as_str().unwrap().to_owned())
                        .collect()
                })
                .unwrap_or_default(),
        };
        let input = ResolveInput {
            config,
            model,
            request: &asked,
            build: &EngineBuild::static_for(kind.spec()),
        };
        let command = adapter(kind).render(&RenderInput::of(input)).unwrap();
        let id = case["id"].as_str().unwrap();
        let pinned = snapshot.iter().find(|entry| entry["id"] == id).unwrap();
        let words = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|word| word.as_str().unwrap().to_owned())
                .collect()
        };
        // Not for Strata or PolyStrata: they carry their whole adapter script as an argument,
        // which the snapshot keeps as a digest.
        assert_eq!(command.args, words(&pinned["args"]), "{id}");
        let env: Vec<String> = command
            .env
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        assert_eq!(env, words(&pinned["env"]), "{id}");
        checked += 1;
    }
    assert_eq!(checked, expected, "harness cases of {kind:?}");
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected bytes are Unix paths; on Windows such a path is not absolute and joins with a backslash"
)]
fn unedited_rows_render_byte_identically_through_render() {
    // The 22 pinned commands, five of them llama.cpp, through the registry's `render`.
    let root = TempDir::new("llama-render-pinned");
    let route: Build = through_the_registry;
    assert_pinned(&root, all_cases_with(&root, route));

    // Every llama.cpp case of the launch harness against the snapshot taken before the typed
    // render existed: the same arguments, in the same order, and the same environment.
    let root = TempDir::new("llama-render-harness");
    let config = harness_config(&root);
    assert_harness_unchanged(&config, BackendKind::LlamaCpp, 33);
}

#[test]
fn a_typed_row_renders_after_the_context_and_before_its_raw_tail() {
    let root = TempDir::new("llama-render-order");
    let profile = Profile {
        kv: Some(KvPrecision::Pair(KvPair {
            k: Some("q4_0".into()),
            v: Some("q4_0".into()),
        })),
        ..Profile::default()
    };
    let config = row_config(&root, &["--jinja", "-b", "512"], Some(profile), 8192);
    let command = launch(&config, "balanced", &[]).unwrap();
    let from = command.args.iter().position(|arg| arg == "-c").unwrap();
    assert_eq!(
        command.args[from..from + 9],
        strings(&[
            "-c", "8192", "-ctk", "q4_0", "-ctv", "q4_0", "--jinja", "-b", "512"
        ])[..]
    );
}

#[test]
fn typed_and_raw_for_one_knob_coexist_and_raw_wins_with_a_note() {
    let root = TempDir::new("llama-render-coexist");
    let profile = Profile {
        sampling: Some(Sampling {
            temperature: Some("0.3".into()),
            ..Sampling::default()
        }),
        ..Profile::default()
    };
    let config = row_config(&root, &["--temp", "0.9"], Some(profile), 8192);
    let plan = plan_of(&config, &request(KEY, "balanced", None, &[])).unwrap();
    let command = plan.built();

    // Both are in the command, the typed one first; the server takes the last.
    let temps: Vec<&String> = command
        .args
        .iter()
        .skip_while(|arg| *arg != "--temp")
        .collect();
    assert_eq!(temps.iter().filter(|arg| ***arg == "--temp").count(), 2);
    assert_eq!(last(command, "--temp").as_deref(), Some("0.9"));
    assert!(
        plan.precedence()
            .contains(&PrecedenceNote::RawOverridesTyped {
                knob: Knob::Sampling
            }),
        "{:?}",
        plan.precedence()
    );
    // The note stays on the plan: the behaviour register lists no output for it.
    assert_eq!(plan.printed_precedence().count(), 0);
    let reading = plan
        .knobs()
        .readings
        .iter()
        .find(|reading| reading.field == "temperature")
        .unwrap();
    assert_eq!(
        (reading.value.as_str(), reading.source),
        ("0.9", KnobSource::Raw)
    );
}

#[test]
fn a_typed_knob_is_credited_to_the_row_and_a_raw_one_to_its_arguments() {
    let root = TempDir::new("llama-render-sources");
    let profile = Profile {
        sampling: Some(Sampling {
            top_k: Some("40".into()),
            ..Sampling::default()
        }),
        ..Profile::default()
    };
    let config = row_config(&root, &["--temp", "0.9"], Some(profile), 8192);
    let plan = plan_of(&config, &request(KEY, "balanced", None, &[])).unwrap();
    let source = |field: &str| {
        plan.knobs()
            .readings
            .iter()
            .find(|reading| reading.field == field)
            .map(|reading| reading.source)
    };
    assert_eq!(source("top_k"), Some(KnobSource::Row));
    assert_eq!(source("temperature"), Some(KnobSource::Raw));
}

#[test]
fn findings_on_readings_are_warnings_typed_values_are_refused() {
    let root = TempDir::new("llama-render-findings");
    // Raw: the launch is built exactly as before and the plan carries the finding.
    let raw = row_config(&root, &["-ctv", "q8_0", "-fa", "off"], None, 8192);
    let plan = plan_of(&raw, &request(KEY, "balanced", None, &[])).unwrap();
    let rules: Vec<&str> = plan
        .knobs()
        .findings
        .iter()
        .map(|finding| finding.rule)
        .collect();
    assert_eq!(rules, ["R-01"]);
    assert_eq!(last(plan.built(), "-ctv").as_deref(), Some("q8_0"));
    assert_eq!(plan.printed_precedence().count(), 0);

    // Typed: the same launch is refused, naming the rule and what the row states.
    let typed = Profile {
        kv: Some(KvPrecision::Pair(KvPair {
            k: None,
            v: Some("q8_0".into()),
        })),
        ..Profile::default()
    };
    let config = row_config(&root, &["-fa", "off"], Some(typed), 8192);
    let refused = launch(&config, "balanced", &[]).unwrap_err();
    assert!(
        matches!(
            &refused,
            LaunchError::TypedRuleViolated { rule: "R-01", .. }
        ),
        "{refused:?}"
    );
    assert!(refused.to_string().contains("flash attention"), "{refused}");
    // A request that sets flash attention on gets past the rule: the findings read the command.
    let command = launch(&config, "balanced", &["-fa", "on"]);
    assert!(command.is_ok(), "{command:?}");
}

#[test]
fn typed_slots_write_np_and_the_context_the_profile_works_out_to() {
    let root = TempDir::new("llama-render-slots");
    let profile = Profile {
        context_per_slot: Some(76_800),
        slots: Some(6),
        slot_policy: Some(SlotPolicy::SplitEvenly),
        ..Profile::default()
    };
    // The catalog row an edited profile loads as: `context` is the per-slot figure times six.
    let config = row_config(&root, &["--jinja"], Some(profile), 460_800);
    let command = launch(&config, "balanced", &[]).unwrap();
    assert_eq!(last(&command, "-c").as_deref(), Some("460800"));
    assert_eq!(last(&command, "-np").as_deref(), Some("6"));
    assert!(!command.args.iter().any(|arg| arg == "--kv-unified"));

    // A per-slot context alone is the pool of the server's own count, which is not stated.
    let alone = Profile {
        context_per_slot: Some(4096),
        ..Profile::default()
    };
    let config = row_config(&root, &[], Some(alone), 4096);
    let command = launch(&config, "balanced", &[]).unwrap();
    assert_eq!(last(&command, "-np"), None);
    assert_eq!(last(&command, "-c").as_deref(), Some("4096"));
    assert!(!crate::model_slots::launch_is_multi_slot(&command));
}

#[test]
fn an_edited_row_renders_before_anything_is_written() {
    // The render of a profile and arguments that are not in the catalog: the context follows
    // the edited profile, not the row's old `context`.
    let root = TempDir::new("llama-render-hypothetical");
    let config = row_config(&root, &["-np", "8"], None, 614_400);
    let model = config.resolve_model(KEY).unwrap();
    let mut profile = Profile::default();
    let keys = RowKeys {
        context: Some(model.context),
        ..RowKeys::default()
    };
    let edit = KnobEdit {
        knob: Knob::Slots,
        field: "count",
        value: "6".into(),
    };
    let lifted = lift(llama_spec(), &model.args, &mut profile, &edit, &keys).unwrap();

    let asked = request(KEY, "balanced", None, &[]);
    let render = |profile: &Profile, raw: &[String]| {
        adapter(BackendKind::LlamaCpp)
            .render(&RenderInput {
                profile,
                raw,
                resolve: ResolveInput {
                    config: &config,
                    model,
                    request: &asked,
                    build: &EngineBuild::static_for(llama_spec()),
                },
            })
            .unwrap()
    };
    let before = render(&Profile::default(), &model.args);
    let after = render(&profile, &lifted.args);
    assert_eq!(last(&before, "-c").as_deref(), Some("614400"));
    assert_eq!(last(&before, "-np").as_deref(), Some("8"));
    assert_eq!(last(&after, "-c").as_deref(), Some("460800"));
    assert_eq!(last(&after, "-np").as_deref(), Some("6"));
}

#[test]
fn projector_off_loads_no_projector() {
    let root = TempDir::new("llama-render-vision");
    let mut config = row_config(&root, &[], None, 4096);
    model_mut(&mut config, KEY).mmproj = Some("vision/mmproj.gguf".into());
    assert!(
        launch(&config, "balanced", &[])
            .unwrap()
            .args
            .contains(&"--mmproj".to_owned())
    );

    let off = Profile {
        vision: Some(Vision {
            projector: Some(VisionProjector::Off),
        }),
        ..Profile::default()
    };
    model_mut(&mut config, KEY).profile = Some(off);
    assert!(
        !launch(&config, "balanced", &[])
            .unwrap()
            .args
            .contains(&"--mmproj".to_owned())
    );
}

#[test]
fn an_engine_with_no_option_for_a_typed_knob_names_the_one_it_would_drop() {
    // PolyStrata has no KV option.
    let root = TempDir::new("llama-render-others");
    let key = "polystrata-test";
    let mut config = super::polystrata_config(&root);
    let poly = |config: &Config| build_command(config, &request(key, "balanced", None, &[]));
    assert!(poly(&config).is_ok());

    // The slots are its own, `--batch`.
    model_mut(&mut config, key).profile = Some(Profile {
        slots: Some(2),
        ..Profile::default()
    });
    assert!(poly(&config).is_ok());

    model_mut(&mut config, key).profile = Some(Profile {
        kv: Some(KvPrecision::Both("int8".into())),
        ..Profile::default()
    });
    let refused = poly(&config).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "model `polystrata-test`: PolyStrata has no option for the typed knob `kv.k`"
    );
}

/// The knobs a row states in its arguments, as the reading of each field that states one value
/// (an edit sets the field, so a field with several readings is lifted with its group instead).
/// The row's `-c` is left out: the adapter takes the row's `context` and drops that token, and an
/// edit of the slots' `context` states the figure of one slot.
pub(super) fn liftable(
    spec: &EngineSpec,
    model: &ModelConfig,
) -> Vec<(Knob, &'static str, String)> {
    let readings = read_source(spec, &model.args, KnobSource::Raw);
    readings
        .iter()
        .filter(|one| {
            (one.knob, one.field) != (Knob::Slots, "context") || spec.kind != BackendKind::LlamaCpp
        })
        .filter(|one| {
            let same = |other: &&crate::launch::knobs::Reading| {
                (other.knob, other.field) == (one.knob, one.field)
            };
            readings.iter().filter(same).count() == 1
        })
        .map(|reading| (reading.knob, reading.field, reading.value.clone()))
        .collect()
}

/// The catalog once a lift is written: the row of `key` as `LiftResult::edited_row` gives it.
pub(super) fn with_lift(
    config: &Config,
    key: &str,
    profile: &Profile,
    lifted: &LiftResult,
) -> Config {
    let mut edited = config.clone();
    let model = model_mut(&mut edited, key);
    *model = lifted.edited_row(model, profile);
    edited
}

/// `args` without any option or standing flag a knob row of llama.cpp lists: what the knobs
/// leave of a launch.
fn without_knobs(spec: &EngineSpec, args: &[String]) -> Vec<String> {
    let valued: Vec<&str> = spec
        .knobs
        .iter()
        .filter(|decl| decl.value != ValueRule::Flag)
        .flat_map(|decl| decl.flags.iter().copied())
        .collect();
    let standing: Vec<&str> = spec
        .knobs
        .iter()
        .filter(|decl| decl.value == ValueRule::Flag)
        .flat_map(|decl| decl.flags.iter().chain(decl.off).copied())
        .collect();
    split_options(args, &valued)
        .kept
        .into_iter()
        .filter(|arg| !standing.contains(&arg.as_str()))
        .collect()
}

/// What a launch says per knob field (the readings of its command) and the rest it passes on.
pub(super) fn semantics(plan: &LaunchPlan) -> (Vec<(Knob, &'static str, String)>, Vec<String>) {
    let readings = plan
        .knobs()
        .readings
        .iter()
        .map(|reading| (reading.knob, reading.field, reading.value.clone()))
        .collect();
    (readings, without_knobs(plan.spec(), &plan.built().args))
}

pub(super) fn sorted(args: &[String]) -> Vec<String> {
    let mut sorted = args.to_vec();
    sorted.sort();
    sorted
}

/// The rows whose lifted launch is the same launch but not the same multiset of tokens: one has
/// the inline forms (`--temp=0.8` is two tokens once typed), one a repeated flag (the dead
/// occurrence leaves with the lift), one the `--fit` spelling the typed form writes as `-fit`.
const SPELLING_CHANGES: [&str; 3] = [
    "harness-llama-inline",
    "harness-llama-repeat",
    "harness-llama-ngl-99",
];

/// Level 2: the plans are the same launch, and for the rows without a change of spelling the
/// same multiset of tokens. Level 3: the same speed-history profile, or a diff that says which id
/// moved.
pub(super) fn assert_same_launch(raw: PlanIn<'_>, typed: PlanIn<'_>, exact: bool, at: &str) {
    let (raw_in, typed_in) = (raw, typed);
    let ((_, raw), (_, typed)) = (raw, typed);
    assert_eq!(semantics(raw), semantics(typed), "{at}");
    if exact {
        assert_eq!(
            sorted(&raw.built().args),
            sorted(&typed.built().args),
            "{at}"
        );
    }
    let diff = identity_diff(raw_in, typed_in).unwrap();
    let same_args = crate::identity::performance_args(&raw.built().args)
        == crate::identity::performance_args(&typed.built().args);
    assert_eq!(
        diff.profile.0 == diff.profile.1,
        same_args,
        "{at}: {diff:?}"
    );
}

#[test]
fn drop_table_keeps_preset_and_mode_outcomes_for_every_lifted_knob() {
    let root = TempDir::new("llama-render-drop-table");
    let config = harness_config(&root);
    let cases: Vec<Value> = serde_json::from_str(HARNESS_CASES).unwrap();
    let mode: Vec<String> = cases
        .iter()
        .find(|case| case["id"] == "mode-qwen-coding")
        .unwrap()["extra_args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap().to_owned())
        .collect();
    let mode: Vec<&str> = mode.iter().map(String::as_str).collect();
    let requests: [(&str, &[&str]); 4] = [
        ("balanced", &[]),
        ("fast", &[]),
        ("low-vram", &[]),
        ("balanced", &mode),
    ];

    let mut lifts = 0;
    let mut covered = std::collections::BTreeSet::new();
    for row in config
        .models
        .iter()
        .filter(|model| model.backend_kind() == BackendKind::LlamaCpp)
    {
        let keys = RowKeys {
            context: Some(row.context),
            ..RowKeys::default()
        };
        for (knob, field, value) in liftable(llama_spec(), row) {
            let mut profile = Profile::default();
            let edit = KnobEdit { knob, field, value };
            let lifted = match lift(llama_spec(), &row.args, &mut profile, &edit, &keys) {
                Ok(lifted) => lifted,
                Err(LiftError::NoTypedForm { .. }) => continue,
                // The flag and the `preserve_thinking` key of the template kwargs are one
                // setting, the later winning: a row that has both keeps them raw.
                Err(LiftError::CarrierInTail {
                    field: "preserve", ..
                }) => continue,
                Err(other) => panic!("{} {field}: {other}", row.key),
            };
            lifts += 1;
            covered.insert(knob.name());
            let edited = with_lift(&config, &row.key, &profile, &lifted);
            for (preset, extra) in requests {
                let asked = request(&row.key, preset, None, extra);
                let raw = plan_of(&config, &asked).unwrap();
                let typed = plan_of(&edited, &asked).unwrap();
                let at = format!("{} {field} {preset} {extra:?}", row.key);
                let exact = !SPELLING_CHANGES.contains(&row.key.as_str());
                assert_same_launch((&config, &raw), (&edited, &typed), exact, &at);
            }
        }
    }
    assert!(lifts > 50, "the harness rows lift in {lifts} ways");
    // The rows state eight of the knobs (none has a rope or a projector).
    let knobs: Vec<&str> = covered.into_iter().collect();
    assert_eq!(
        knobs,
        [
            "kv",
            "max_output_tokens",
            "placement",
            "prefill_chunk",
            "reasoning",
            "sampling",
            "slots",
            "speculative"
        ]
    );
}

#[test]
fn identity_diff_names_the_ids_a_lift_moves_and_those_it_leaves() {
    let root = TempDir::new("llama-render-identity");
    let config = row_config(&root, &["-n", "1000", "-ctk", "q8_0"], None, 8192);
    let keys = RowKeys {
        context: Some(8192),
        ..RowKeys::default()
    };
    let lift_with = |knob, field, value: &str| {
        let mut profile = Profile::default();
        let edit = KnobEdit {
            knob,
            field,
            value: value.into(),
        };
        let model = config.resolve_model(KEY).unwrap();
        let lifted = lift(llama_spec(), &model.args, &mut profile, &edit, &keys).unwrap();
        with_lift(&config, KEY, &profile, &lifted)
    };
    let asked = request(KEY, "balanced", None, &[]);
    let before = plan_of(&config, &asked).unwrap();

    // The output length does not shape the speed profile or the saved cache.
    let longer = plan_of(&lift_with(Knob::MaxOutputTokens, "tokens", "2000"), &asked).unwrap();
    let diff = identity_diff((&config, &before), (&config, &longer)).unwrap();
    assert_eq!(diff.profile.0, diff.profile.1, "{diff:?}");
    assert_eq!(
        diff.profile.0,
        before.profile_identity(&model_artifact(&before), None).id
    );

    // The KV type does: both ids move, and the diff carries the ids the plans compute.
    let smaller = plan_of(&lift_with(Knob::Kv, "k", "q4_0"), &asked).unwrap();
    let diff = identity_diff((&config, &before), (&config, &smaller)).unwrap();
    assert_ne!(diff.profile.0, diff.profile.1);
    assert_ne!(diff.cache.0, diff.cache.1);
    assert_eq!(diff.cache.0, before.cache_identity());
    assert_eq!(diff.cache.1, smaller.cache_identity());
    assert_eq!(
        diff.profile.1,
        smaller.profile_identity(&model_artifact(&smaller), None).id
    );
}

/// The weights the command names, as the profile identity hashes them.
fn model_artifact(plan: &LaunchPlan) -> std::path::PathBuf {
    plan.facts().model_artifact.clone().map(Into::into).unwrap()
}

#[test]
fn lifting_a_row_without_np_leaves_the_slot_count_and_the_slot_cache_alone() {
    let root = TempDir::new("llama-render-no-np");
    let config = row_config(&root, &["--jinja", "-ctk", "q8_0"], None, 32_768);
    let keys = RowKeys {
        context: Some(32_768),
        ..RowKeys::default()
    };
    let asked = request(KEY, "balanced", None, &[]);
    let raw = plan_of(&config, &asked).unwrap();
    assert!(!raw.facts().slots.is_several());
    assert!(!crate::model_slots::launch_is_multi_slot(raw.built()));

    let edits = [
        (Knob::Kv, "k", "q8_0"),
        (Knob::Sampling, "temperature", "0.5"),
        (Knob::Slots, "context", "16384"),
    ];
    for (knob, field, value) in edits {
        let model = config.resolve_model(KEY).unwrap();
        let mut profile = Profile::default();
        let edit = KnobEdit {
            knob,
            field,
            value: value.into(),
        };
        let lifted = lift(llama_spec(), &model.args, &mut profile, &edit, &keys).unwrap();
        let plan = plan_of(&with_lift(&config, KEY, &profile, &lifted), &asked).unwrap();

        assert_eq!(plan.facts().slots.parallel_slots, None, "{field}");
        assert!(!plan.facts().slots.is_several(), "{field}");
        assert!(
            !crate::model_slots::launch_is_multi_slot(plan.built()),
            "{field}"
        );
        assert_eq!(
            plan.facts().shape.effective_slots,
            raw.facts().shape.effective_slots
        );
        for option in ["-np", "--parallel", "--kv-unified", "--no-kv-unified"] {
            assert!(
                !plan.built().args.iter().any(|arg| arg == option),
                "{field} {option}"
            );
        }
    }
    // Stating a count is an edit of the count, and it is the one thing that does state one.
    let model = config.resolve_model(KEY).unwrap();
    let mut profile = Profile::default();
    let edit = KnobEdit {
        knob: Knob::Slots,
        field: "count",
        value: "6".into(),
    };
    let lifted = lift(llama_spec(), &model.args, &mut profile, &edit, &keys).unwrap();
    let plan = plan_of(&with_lift(&config, KEY, &profile, &lifted), &asked).unwrap();
    assert!(plan.facts().slots.is_several());
}

#[test]
fn underscore_spellings_are_read_as_the_options_they_are() {
    let root = TempDir::new("llama-render-underscores");
    let raw = [
        "--cache_type_v",
        "q8_0",
        "--flash_attn",
        "off",
        "--n_cpu_moe",
        "4",
    ];
    let config = row_config(&root, &raw, None, 8192);
    let plan = plan_of(&config, &request(KEY, "balanced", None, &[])).unwrap();

    let read: Vec<(&str, &str)> = plan
        .knobs()
        .readings
        .iter()
        .filter(|reading| reading.source == KnobSource::Raw)
        .map(|reading| (reading.field, reading.value.as_str()))
        .collect();
    assert!(
        read.contains(&("v", "q8_0")) && read.contains(&("cpu_moe_layers", "4")),
        "{read:?}"
    );
    let rules: Vec<&str> = plan
        .knobs()
        .findings
        .iter()
        .map(|finding| finding.rule)
        .collect();
    assert_eq!(rules, ["R-01"]);
    // The command is the row's words, not the engine's: nothing was rewritten.
    assert!(
        plan.built()
            .args
            .windows(2)
            .any(|pair| pair == ["--cache_type_v", "q8_0"])
    );
}

#[test]
fn the_schema_2_example_names_each_slot_option_once() {
    // The worked example of the schema 2 catalog: the profile states the slots, `args` does not
    // repeat them, and the launch names each of them once.
    let root = TempDir::new("llama-render-example");
    let text = include_str!("../../../examples/schema-v2.models.toml");
    let path = root.write("example.models.toml", text);
    let config = Config::load_with_env(&path, |_| None).unwrap();
    let command = build_command(&config, &request("example-swarm", "balanced", None, &[])).unwrap();
    let count = |flag: &str| command.args.iter().filter(|arg| *arg == flag).count();
    assert_eq!((count("-np"), count("--parallel")), (1, 0));
    assert_eq!(last(&command, "-np").as_deref(), Some("8"));
    assert_eq!(last(&command, "-c").as_deref(), Some("614400"));
}
