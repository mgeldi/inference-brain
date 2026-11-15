//! Strata and PolyStrata render the typed knobs of a row: an unedited row renders the
//! bytes it always did, a lifted row is the same launch in the adapter's normal form, Strata keeps
//! hoisting its expert-profile kind and its vision options out of the policy, the slots become one
//! `--batch` and never the server's `--parallel`, and a typed knob the engine has no option for
//! is still refused by name, when the catalog loads.

use super::adapter_resolution::through_the_registry;
use super::{
    Build, all_cases_with, assert_pinned, model_mut, polystrata_config, request, strata_config,
    strings,
};
use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::{EngineBuild, EngineSpec};
use crate::backend_kind::knobs::{Knob, ValueRule};
use crate::backends::adapter::{RenderInput, ResolveInput, adapter};
use crate::backends::builds::EngineBuilds;
use crate::config::schema_v2::{
    KvPrecision, Rope, RopeScaling, Sampling, TokenLimit, Vision, VisionProjector,
};
use crate::config::{Config, ConfigError, ModelConfig, Profile};
use crate::launch::argv::split_options;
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

/// The Strata row of `strata_config`: a llama.cpp fixture row repointed at a Strata runtime.
const STRATA_KEY: &str = "llama-test";
const POLY_KEY: &str = "polystrata-test";

fn spec_of(kind: BackendKind) -> &'static EngineSpec {
    kind.spec()
}

fn harness_config(root: &TempDir) -> Config {
    let catalog = root.write("harness.models.toml", HARNESS_CATALOG);
    let overlay = root.write("harness.local.toml", HARNESS_OVERLAY);
    Config::load_with_env(&catalog, |name| {
        (name == "INFERENCE_BRAIN_LOCAL_CONFIG").then(|| overlay.clone().into_os_string())
    })
    .unwrap()
}

fn plan_of(config: &Config, request: &LaunchRequest) -> Result<LaunchPlan, LaunchError> {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        request,
        LaunchRole::Preview,
    )
}

fn launch(config: &Config, key: &str, preset: &str, extra: &[&str]) -> LaunchCommand {
    build_command(config, &request(key, preset, None, extra)).unwrap()
}

/// The value after the first `name` of the command.
fn value_of<'a>(command: &'a LaunchCommand, name: &str) -> Option<&'a str> {
    let at = command.args.iter().position(|arg| arg == name)?;
    command.args.get(at + 1).map(String::as_str)
}

fn count_of(command: &LaunchCommand, name: &str) -> usize {
    command.args.iter().filter(|arg| *arg == name).count()
}

fn index_of(command: &LaunchCommand, name: &str) -> usize {
    command
        .args
        .iter()
        .position(|arg| arg == name)
        .unwrap_or_else(|| panic!("{name} is not in {:?}", command.args))
}

/// `args` with the embedded adapter source (`-c SOURCE`) replaced by its digest, as the launch
/// harness writes its snapshot.
fn masked(args: &[String]) -> Vec<String> {
    use sha2::{Digest, Sha256};
    let mut masked = args.to_vec();
    if let (Some("-c"), Some(source)) = (args.first().map(String::as_str), args.get(1)) {
        let digest: String = Sha256::digest(source.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        masked[1] = format!("<script:{}>", &digest[..16]);
    }
    masked
}

/// The harness commands of the kind against the snapshot taken before the typed render existed:
/// the same arguments, in the same order, and the same environment. Returns how many it checked.
fn harness_commands_are_unchanged(kind: BackendKind) -> usize {
    let root = TempDir::new("strata-render-harness");
    let config = harness_config(&root);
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
            port: None,
            extra_args: Vec::new(),
        };
        let input = ResolveInput {
            config: &config,
            model,
            request: &asked,
            build: &EngineBuild::static_for(spec_of(kind)),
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
        assert_eq!(masked(&command.args), words(&pinned["args"]), "{id}");
        let env: Vec<String> = command
            .env
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        assert_eq!(env, words(&pinned["env"]), "{id}");
        checked += 1;
    }
    checked
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected bytes are Unix paths; on Windows such a path is not absolute and joins with a backslash"
)]
fn strata_unedited_rows_render_byte_identically() {
    // The pinned commands (three of them Strata, two PolyStrata) through the registry's `render`.
    let root = TempDir::new("strata-render-pinned");
    let route: Build = through_the_registry;
    assert_pinned(&root, all_cases_with(&root, route));
    assert_eq!(harness_commands_are_unchanged(BackendKind::Strata), 2);
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected bytes are Unix paths; on Windows such a path is not absolute and joins with a backslash"
)]
fn polystrata_unedited_rows_render_byte_identically() {
    assert_eq!(harness_commands_are_unchanged(BackendKind::PolyStrata), 2);
}

/// The knobs a row states in its arguments, as the reading of each field that states one value
/// (an edit sets the field, so a field with several readings is lifted with its group instead).
fn liftable(kind: BackendKind, model: &ModelConfig) -> Vec<(Knob, &'static str, String)> {
    let readings = read_source(spec_of(kind), &model.args, KnobSource::Raw);
    readings
        .iter()
        .filter(|one| {
            let same = |other: &&crate::launch::knobs::Reading| {
                (other.knob, other.field) == (one.knob, one.field)
            };
            readings.iter().filter(same).count() == 1
        })
        .map(|reading| (reading.knob, reading.field, reading.value.clone()))
        .collect()
}

fn keys_of(model: &ModelConfig) -> RowKeys<'static> {
    RowKeys {
        context: Some(model.context),
        ..RowKeys::default()
    }
}

/// The catalog once a lift is written: the row of `key` as `LiftResult::edited_row` gives it.
fn with_lift(config: &Config, key: &str, profile: &Profile, lifted: &LiftResult) -> Config {
    let mut edited = config.clone();
    let model = model_mut(&mut edited, key);
    *model = lifted.edited_row(model, profile);
    edited
}

/// `args` without any option or standing flag a knob row of the engine lists: what the knobs
/// leave of a launch.
fn without_knobs(kind: BackendKind, args: &[String]) -> Vec<String> {
    let spec = spec_of(kind);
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
fn semantics(plan: &LaunchPlan) -> (Vec<(Knob, &'static str, String)>, Vec<String>) {
    let readings = plan
        .knobs()
        .readings
        .iter()
        .map(|reading| (reading.knob, reading.field, reading.value.clone()))
        .collect();
    (
        readings,
        without_knobs(plan.built().backend, &plan.built().args),
    )
}

fn sorted(args: &[String]) -> Vec<String> {
    let mut sorted = args.to_vec();
    sorted.sort();
    sorted
}

/// Level 2: the plans are the same launch and the same multiset of tokens. Level 3: the same
/// speed-history profile, or a diff that says which id moved.
fn assert_same_launch(raw_in: PlanIn<'_>, typed_in: PlanIn<'_>, at: &str) {
    let ((_, raw), (_, typed)) = (raw_in, typed_in);
    assert_eq!(semantics(raw), semantics(typed), "{at}");
    assert_eq!(
        sorted(&raw.built().args),
        sorted(&typed.built().args),
        "{at}"
    );
    let diff = identity_diff(raw_in, typed_in).unwrap();
    let same_args = crate::identity::performance_args(&raw.built().args)
        == crate::identity::performance_args(&typed.built().args);
    assert_eq!(
        diff.profile.0 == diff.profile.1,
        same_args,
        "{at}: {diff:?}"
    );
}

/// The Strata and PolyStrata rows the lift tests run on, each with presets and a request that
/// state options of their own, so that the sources are in play.
fn rows(root: &TempDir) -> Vec<(BackendKind, Config, String)> {
    let mut rows = Vec::new();
    let harness = harness_config(root);
    for (kind, key) in [
        (BackendKind::Strata, "harness-strata"),
        (BackendKind::PolyStrata, "harness-polystrata"),
    ] {
        rows.push((kind, harness.clone(), key.to_owned()));
    }
    let mut strata = strata_config(root);
    strata.presets.insert(
        "tuned".into(),
        strings(&["--temperature", "0.5", "--spec=2"]),
    );
    rows.push((BackendKind::Strata, strata, STRATA_KEY.to_owned()));
    let mut poly = polystrata_config(root);
    poly.presets.insert(
        "tuned".into(),
        strings(&["--threads", "8", "--window=4", "--top-k", "30"]),
    );
    // Options of the knobs PolyStrata declares, on top of the fixture row's.
    model_mut(&mut poly, POLY_KEY).args.extend(strings(&[
        "--prompt-batch",
        "512",
        "--temperature",
        "0.6",
        "--top-k",
        "40",
        "--min-p",
        "0.05",
        "--default-max-tokens",
        "8192",
        "--window",
        "6",
        "--draft-model",
        "/synthetic/draft.gguf",
        "--batch",
        "3",
    ]));
    rows.push((BackendKind::PolyStrata, poly, POLY_KEY.to_owned()));
    rows
}

/// The requests the lifted rows of `kind` are compared under: the presets that exist in the
/// catalog, and request arguments that restate options of the row.
fn requests_of(kind: BackendKind) -> [(&'static str, &'static [&'static str]); 3] {
    match kind {
        BackendKind::PolyStrata => [
            ("balanced", &[]),
            ("tuned", &["--top-k", "32"]),
            (
                "balanced",
                &[
                    "--expert-profile-seed=/synthetic/seed.txt",
                    "--temperature=0.2",
                ],
            ),
        ],
        _ => [
            ("balanced", &[]),
            ("tuned", &["--top-k", "32", "--prefill=auto"]),
            (
                "balanced",
                &["--expert-profile-kind=coder", "--temperature=0.2"],
            ),
        ],
    }
}

/// Lifts one reading of the row `key` into a profile, if the profile can state it: the catalog
/// once the lift is written, or `None` for a field with no typed form or a word the profile cannot
/// spell (`--prefill auto`), which stay raw.
fn lifted_catalog(
    (kind, config, key): (BackendKind, &Config, &str),
    (knob, field, value): (Knob, &'static str, String),
) -> Option<Config> {
    let row = config.resolve_model(key).unwrap();
    let mut profile = Profile::default();
    let edit = KnobEdit { knob, field, value };
    match lift(spec_of(kind), &row.args, &mut profile, &edit, &keys_of(row)) {
        Ok(lifted) => Some(with_lift(config, key, &profile, &lifted)),
        Err(LiftError::NoTypedForm { .. } | LiftError::ValueRefused { .. }) => None,
        Err(other) => panic!("{key} {field}: {other}"),
    }
}

/// The row `key` of `config` and of `edited` (the catalog once a lift of `field` is written)
/// are the same launch under every request that applies to the catalog.
fn assert_same_under_requests(
    config: &Config,
    edited: &Config,
    (kind, key, field): (BackendKind, &str, &str),
) {
    for (preset, extra) in requests_of(kind) {
        // The preset only exists in two of the catalogs.
        if !config.presets.contains_key(preset) {
            continue;
        }
        let asked = request(key, preset, None, extra);
        let raw = plan_of(config, &asked).unwrap();
        let typed = plan_of(edited, &asked).unwrap();
        assert_same_launch(
            (config, &raw),
            (edited, &typed),
            &format!("{key} {field} {preset} {extra:?}"),
        );
    }
}

#[test]
fn strata_lifting_each_group_meets_level_2_and_level_3_or_shows_the_identity_diff() {
    let root = TempDir::new("strata-render-lifts");
    let mut lifts = 0;
    let mut covered = std::collections::BTreeSet::new();
    for (kind, config, key) in rows(&root) {
        let row = config.resolve_model(&key).unwrap();
        for reading in liftable(kind, row) {
            let (knob, field) = (reading.0, reading.1);
            let Some(edited) = lifted_catalog((kind, &config, &key), reading) else {
                continue;
            };
            lifts += 1;
            covered.insert((kind.as_str(), knob.name()));
            assert_same_under_requests(&config, &edited, (kind, &key, field));
        }
    }
    assert!(lifts >= 18, "the rows lift in {lifts} ways");
    for expected in [
        ("strata", "speculative"),
        ("strata", "sampling"),
        ("strata", "max_output_tokens"),
        ("strata", "kv"),
        ("polystrata", "prefill_chunk"),
        ("polystrata", "sampling"),
        ("polystrata", "slots"),
        ("polystrata", "speculative"),
    ] {
        assert!(covered.contains(&expected), "{expected:?} in {covered:?}");
    }
}

#[test]
fn strata_hoisting_survives_a_lift() {
    let root = TempDir::new("strata-render-hoist");
    let mut config = strata_config(&root);
    // The expert-profile kind is stated in the row, among the policy options.
    model_mut(&mut config, STRATA_KEY)
        .args
        .extend(strings(&["--expert-profile-kind", "coder"]));
    let before = launch(&config, STRATA_KEY, "balanced", &[]);

    // Three lifts, one after the other: the draft depth, the temperature and the slots.
    let mut edited = config.clone();
    let mut profile = Profile::default();
    for (knob, field, value) in [
        (Knob::Speculative, "draft_tokens", "3"),
        (Knob::Sampling, "temperature", "0.5"),
        (Knob::Slots, "count", "2"),
    ] {
        let row = edited.resolve_model(STRATA_KEY).unwrap().clone();
        let edit = KnobEdit {
            knob,
            field,
            value: value.into(),
        };
        let lifted = lift(
            spec_of(BackendKind::Strata),
            &row.args,
            &mut profile,
            &edit,
            &keys_of(&row),
        )
        .unwrap();
        edited = with_lift(&edited, STRATA_KEY, &profile, &lifted);
    }
    let after = launch(&edited, STRATA_KEY, "balanced", &[]);

    // `--expert-profile-kind` stays before the identity block, once, and the vision quartet stays
    // between the slot cache and the policy.
    for command in [&before, &after] {
        assert_eq!(count_of(command, "--expert-profile-kind"), 1);
        assert!(
            index_of(command, "--expert-profile-kind") < index_of(command, "--served-model-name")
        );
        let vision = index_of(command, "--vision-exe");
        assert!(index_of(command, "--expert-profile-save") < vision);
        assert_eq!(command.args[vision + 2], "--mmproj");
    }
    let policy = |command: &LaunchCommand| index_of(command, "--vision-exe") + 4;
    // Everything up to the policy is the same bytes: the lift only touched the policy block.
    assert_eq!(before.args[..policy(&before)], after.args[..policy(&after)]);
    // The typed knobs open the policy block, in the order of the spec's rows, the raw tail
    // follows, and the hoisted option is not among them.
    let opening = policy(&after);
    assert_eq!(
        after.args[opening..opening + 6],
        strings(&["--spec", "3", "--temperature", "0.5", "--batch", "2"])[..]
    );
    assert!(!after.args[opening..].contains(&"--expert-profile-kind".to_owned()));
    // The same options, the same values.
    assert_eq!(value_of(&after, "--expert-profile-kind"), Some("coder"));
}

#[test]
fn strata_typed_batch_renders_once_and_never_as_the_server_parallel() {
    let root = TempDir::new("strata-render-batch");
    let mut config = strata_config(&root);
    model_mut(&mut config, STRATA_KEY).profile = Some(Profile {
        slots: Some(4),
        ..Profile::default()
    });
    let command = launch(&config, STRATA_KEY, "balanced", &[]);
    assert_eq!(count_of(&command, "--batch"), 1);
    assert_eq!(value_of(&command, "--batch"), Some("4"));
    for server_option in ["--parallel", "-np", "--slots"] {
        assert_eq!(count_of(&command, server_option), 0, "{server_option}");
    }
    assert!(crate::model_slots::launch_is_multi_slot(&command));

    // A row that states the count with the alias lifts to the one spelling the adapter writes.
    let mut config = strata_config(&root);
    model_mut(&mut config, STRATA_KEY)
        .args
        .extend(strings(&["--slots", "3"]));
    let row = config.resolve_model(STRATA_KEY).unwrap();
    let mut profile = Profile::default();
    let edit = KnobEdit {
        knob: Knob::Slots,
        field: "count",
        value: "3".into(),
    };
    let lifted = lift(
        spec_of(BackendKind::Strata),
        &row.args,
        &mut profile,
        &edit,
        &keys_of(row),
    )
    .unwrap();
    assert!(!lifted.args.contains(&"--slots".to_owned()));
    let command = launch(
        &with_lift(&config, STRATA_KEY, &profile, &lifted),
        STRATA_KEY,
        "balanced",
        &[],
    );
    assert_eq!(count_of(&command, "--batch"), 1);
    assert_eq!(count_of(&command, "--slots"), 0);
    assert_eq!(value_of(&command, "--batch"), Some("3"));

    // The engine takes up to eight, and a count the profile cannot state is not an edit.
    model_mut(&mut config, STRATA_KEY).profile = Some(Profile {
        slots: Some(9),
        ..Profile::default()
    });
    let refused = build_command(&config, &request(STRATA_KEY, "balanced", None, &[])).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "invalid Strata option `--batch` value `9`"
    );
    let mut profile = Profile::default();
    let edit = KnobEdit {
        knob: Knob::Slots,
        field: "count",
        value: "0".into(),
    };
    let refused = lift(
        spec_of(BackendKind::Strata),
        &[],
        &mut profile,
        &edit,
        &RowKeys::default(),
    );
    assert!(matches!(refused, Err(LiftError::ValueRefused { .. })));
}

#[test]
fn strata_typed_one_slot_states_nothing() {
    // Strata runs one request at a time for zero and for one, PolyStrata would run `--batch 1` as a
    // batch of one with a sequence of its own: a profile that counts one slot writes no option.
    let root = TempDir::new("strata-render-one-slot");
    for (kind, mut config, key) in [
        (BackendKind::Strata, strata_config(&root), STRATA_KEY),
        (BackendKind::PolyStrata, polystrata_config(&root), POLY_KEY),
    ] {
        let one = Profile {
            slots: Some(1),
            ..Profile::default()
        };
        model_mut(&mut config, key).profile = Some(one);
        let command = launch(&config, key, "balanced", &[]);
        for option in ["--batch", "--slots", "--parallel"] {
            assert_eq!(count_of(&command, option), 0, "{key} {option}");
        }
        assert!(!crate::model_slots::launch_is_multi_slot(&command), "{key}");

        // Two is a count, and is written once.
        model_mut(&mut config, key).profile = Some(Profile {
            slots: Some(2),
            ..Profile::default()
        });
        let command = launch(&config, key, "balanced", &[]);
        assert_eq!(count_of(&command, "--batch"), 1, "{key}");
        assert_eq!(value_of(&command, "--batch"), Some("2"), "{key}");

        // A row that spells the single slot out keeps it while another knob is lifted, and an
        // edit that states one slot replaces it: the profile says one, and the render is silent.
        model_mut(&mut config, key).profile = None;
        model_mut(&mut config, key)
            .args
            .extend(strings(&["--slots", "1"]));
        let row = config.resolve_model(key).unwrap();
        let lift_of = |knob, field, value: &str| {
            let mut profile = Profile::default();
            let edit = KnobEdit {
                knob,
                field,
                value: value.into(),
            };
            let lifted = lift(spec_of(kind), &row.args, &mut profile, &edit, &keys_of(row));
            (profile, lifted.unwrap())
        };
        let (profile, lifted) = lift_of(Knob::Sampling, "temperature", "0.5");
        assert!(lifted.args.contains(&"--slots".to_owned()), "{key}");
        let kept = with_lift(&config, key, &profile, &lifted);
        assert_eq!(count_of(&launch(&kept, key, "balanced", &[]), "--slots"), 1);
        let (profile, lifted) = lift_of(Knob::Slots, "count", "1");
        assert!(!lifted.args.contains(&"--slots".to_owned()), "{key}");
        let edited = launch(
            &with_lift(&config, key, &profile, &lifted),
            key,
            "balanced",
            &[],
        );
        for option in ["--batch", "--slots"] {
            assert_eq!(count_of(&edited, option), 0, "{key} {option}");
        }
    }
}

#[test]
fn polystrata_typed_groups_render_before_the_raw_tail() {
    let root = TempDir::new("polystrata-render-order");
    let mut config = polystrata_config(&root);
    let raw_tail: Vec<String> = config.resolve_model(POLY_KEY).unwrap().args.clone();
    model_mut(&mut config, POLY_KEY).profile = Some(Profile {
        prefill_chunk: Some(512),
        slots: Some(3),
        max_output_tokens: Some(TokenLimit::Tokens(8192)),
        sampling: Some(Sampling {
            temperature: Some("0.6".into()),
            top_k: Some("40".into()),
            ..Sampling::default()
        }),
        ..Profile::default()
    });
    let command = launch(&config, POLY_KEY, "balanced", &[]);

    // After the identity and the resolved seed come the typed knobs in the order of the spec's
    // rows, then the row's own arguments (the seed written in them is the one resolved above).
    let at = index_of(&command, "--max-context");
    let seed = index_of(&command, "--expert-profile-seed");
    assert!(at < seed);
    let typed = strings(&[
        "--prompt-batch",
        "512",
        "--temperature",
        "0.6",
        "--top-k",
        "40",
        "--default-max-tokens",
        "8192",
        "--batch",
        "3",
    ]);
    assert_eq!(command.args[seed + 2..seed + 2 + typed.len()], typed[..]);
    let tail_start = seed + 2 + typed.len();
    let tail: Vec<String> = command.args[tail_start..].to_vec();
    let without_seed = raw_tail
        .iter()
        .enumerate()
        .filter(|(index, arg)| {
            // The seed and its path are written once, before: the tail has neither.
            !(arg.as_str() == "--expert-profile-seed"
                || raw_tail.get(index.wrapping_sub(1)).map(String::as_str)
                    == Some("--expert-profile-seed"))
        })
        .map(|(_, arg)| arg.clone())
        .collect::<Vec<_>>();
    assert_eq!(tail, without_seed);
    assert_eq!(count_of(&command, "--expert-profile-seed"), 1);
    assert_eq!(count_of(&command, "--tokenizer"), 1);

    // The typed knobs are credited to the row, the raw ones to its arguments.
    let plan = plan_of(&config, &request(POLY_KEY, "balanced", None, &[])).unwrap();
    let source = |field: &str| {
        plan.knobs()
            .readings
            .iter()
            .find(|reading| reading.field == field)
            .map(|reading| reading.source)
    };
    assert_eq!(source("top_k"), Some(KnobSource::Row));
    assert_eq!(source("tokenizer"), Some(KnobSource::Raw));
}

#[test]
fn a_raw_argument_that_states_a_typed_field_comes_later_and_counts() {
    let root = TempDir::new("strata-render-coexist");
    let mut config = strata_config(&root);
    let model = model_mut(&mut config, STRATA_KEY);
    model.profile = Some(Profile {
        sampling: Some(Sampling {
            temperature: Some("0.3".into()),
            ..Sampling::default()
        }),
        ..Profile::default()
    });
    // The row's own `--temperature 1.0` is the raw one.
    let plan = plan_of(&config, &request(STRATA_KEY, "balanced", None, &[])).unwrap();
    let command = plan.built();
    let temperatures: Vec<&str> = command
        .args
        .iter()
        .zip(command.args.iter().skip(1))
        .filter(|(name, _)| *name == "--temperature")
        .map(|(_, value)| value.as_str())
        .collect();
    assert_eq!(temperatures, ["0.3", "1.0"]);
    assert!(
        plan.precedence()
            .contains(&PrecedenceNote::RawOverridesTyped {
                knob: Knob::Sampling
            }),
        "{:?}",
        plan.precedence()
    );
    let reading = plan
        .knobs()
        .readings
        .iter()
        .find(|reading| reading.field == "temperature")
        .unwrap();
    assert_eq!(
        (reading.value.as_str(), reading.source),
        ("1.0", KnobSource::Raw)
    );

    // A typed knob the row's arguments do not state is credited to the profile.
    model_mut(&mut config, STRATA_KEY).profile = Some(Profile {
        sampling: Some(Sampling {
            min_p: None,
            top_p: Some("0.8".into()),
            ..Sampling::default()
        }),
        ..Profile::default()
    });
    model_mut(&mut config, STRATA_KEY)
        .args
        .retain(|arg| arg != "--top-p" && arg != "0.95");
    let plan = plan_of(&config, &request(STRATA_KEY, "balanced", None, &[])).unwrap();
    let top_p = plan
        .knobs()
        .readings
        .iter()
        .find(|reading| reading.field == "top_p")
        .unwrap();
    assert_eq!(
        (top_p.value.as_str(), top_p.source),
        ("0.8", KnobSource::Row)
    );
}

#[test]
fn a_typed_value_the_engine_refuses_is_refused_in_the_words_of_the_same_value_in_args() {
    let root = TempDir::new("strata-render-values");
    let mut config = strata_config(&root);
    for (profile, option, value) in [
        (
            Profile {
                sampling: Some(Sampling {
                    top_k: Some("0.5".into()),
                    ..Sampling::default()
                }),
                ..Profile::default()
            },
            "--top-k",
            "0.5",
        ),
        (
            Profile {
                max_output_tokens: Some(TokenLimit::Unlimited),
                ..Profile::default()
            },
            "--default-max-tokens",
            "unlimited",
        ),
    ] {
        model_mut(&mut config, STRATA_KEY).profile = Some(profile);
        let refused =
            build_command(&config, &request(STRATA_KEY, "balanced", None, &[])).unwrap_err();
        assert_eq!(
            refused.to_string(),
            format!("invalid Strata option `{option}` value `{value}`")
        );
    }
}

#[test]
fn the_kv_type_is_strata_s_one_kv_option() {
    // `--kv` takes one type for both sides: a profile that states one type writes it once.
    let root = TempDir::new("strata-render-kv");
    let mut config = strata_config(&root);
    let model = model_mut(&mut config, STRATA_KEY);
    model.args.retain(|arg| arg != "--kv" && arg != "int8");
    model.profile = Some(Profile {
        kv: Some(KvPrecision::Both("int8".into())),
        ..Profile::default()
    });
    let command = launch(&config, STRATA_KEY, "balanced", &[]);
    assert_eq!(count_of(&command, "--kv"), 1);
    assert_eq!(value_of(&command, "--kv"), Some("int8"));
    for side in ["-ctk", "-ctv", "--kv-k", "--kv-v"] {
        assert_eq!(count_of(&command, side), 0, "{side}");
    }
}

#[test]
fn rope_scaling_off_is_the_none_the_engine_spells() {
    let root = TempDir::new("strata-render-rope");
    let mut config = strata_config(&root);
    model_mut(&mut config, STRATA_KEY).profile = Some(Profile {
        rope: Some(Rope {
            scaling: Some(RopeScaling::Off),
            ..Rope::default()
        }),
        ..Profile::default()
    });
    let command = launch(&config, STRATA_KEY, "balanced", &[]);
    assert_eq!(value_of(&command, "--rope-scaling"), Some("none"));

    // And back: a row that says `none` lifts to `off` and renders `none` again.
    let mut config = strata_config(&root);
    model_mut(&mut config, STRATA_KEY)
        .args
        .extend(strings(&["--rope-scaling", "none"]));
    let row = config.resolve_model(STRATA_KEY).unwrap();
    let mut profile = Profile::default();
    let edit = KnobEdit {
        knob: Knob::Rope,
        field: "scaling",
        value: "none".into(),
    };
    let lifted = lift(
        spec_of(BackendKind::Strata),
        &row.args,
        &mut profile,
        &edit,
        &keys_of(row),
    )
    .unwrap();
    assert_eq!(
        profile.rope.as_ref().and_then(|rope| rope.scaling.as_ref()),
        Some(&RopeScaling::Off)
    );
    let command = launch(
        &with_lift(&config, STRATA_KEY, &profile, &lifted),
        STRATA_KEY,
        "balanced",
        &[],
    );
    assert_eq!(count_of(&command, "--rope-scaling"), 1);
    assert_eq!(value_of(&command, "--rope-scaling"), Some("none"));
}

#[test]
fn a_projector_switched_off_next_to_vision_in_args_is_refused_and_otherwise_states_nothing() {
    let root = TempDir::new("strata-render-vision");
    let mut config = strata_config(&root);
    model_mut(&mut config, STRATA_KEY).profile = Some(Profile {
        vision: Some(Vision {
            projector: Some(VisionProjector::Off),
        }),
        ..Profile::default()
    });
    // The fixture row has `--vision`: loading the projector contradicts the profile.
    let refused = build_command(&config, &request(STRATA_KEY, "balanced", None, &[])).unwrap_err();
    assert_eq!(
        refused.to_string(),
        format!(
            "model `{STRATA_KEY}`: the typed knob `vision.projector` contradicts the raw option `--vision` in `args`"
        )
    );
    // Without `--vision` the engine loads no projector, which is what the profile says.
    let model = model_mut(&mut config, STRATA_KEY);
    model
        .args
        .retain(|arg| !["--vision", "--image-max-tokens", "1024"].contains(&arg.as_str()));
    model.mmproj = None;
    let command = launch(&config, STRATA_KEY, "balanced", &[]);
    assert_eq!(count_of(&command, "--vision-exe"), 0);
}

/// A schema 2 catalog of one Strata-family row `m`, with `profile` after the row and `args`.
fn catalog_of(kind: &str, profile: &str, args: &str) -> String {
    format!(
        r#"schema = 2
[settings]
default_model = "m"
default_preset = "balanced"
default_port = 8081
model_dir = "/srv/models"

[backends.engine]
kind = "{kind}"
program = "/bin/true"

[presets.balanced]
args = []

[[models]]
key = "m"
file = "m.gguf"
alias = "m"
purpose = "test"
context = 8192
quant = "Q4"
kv = "int8"
backend = "synthetic"
backend_kind = "{kind}"
backend_runtime = "engine"
hint = "test"
args = [{args}]
{profile}
"#
    )
}

fn load(text: &str) -> Result<Config, ConfigError> {
    let temp = TempDir::new("strata-typed-profile");
    let path = temp.write("inference-brain.models.toml", text);
    Config::load_with_env(&path, |_| None)
}

#[test]
fn the_typed_knobs_strata_and_polystrata_render_load_and_the_rest_is_refused_by_name() {
    let rendered = "[models.profile]\nslots = 2\nprefill_chunk = 2048\nmax_output_tokens = 4096\nsampling = { temperature = \"0.6\", top_k = \"40\" }";
    for kind in ["strata", "polystrata"] {
        let loaded = load(&catalog_of(kind, rendered, ""));
        assert!(loaded.is_ok(), "{kind}: {:?}", loaded.err());
    }
    // A knob the engine has no option for is the error of the file, naming the model and the knob.
    for (kind, family) in [("strata", "Strata"), ("polystrata", "PolyStrata")] {
        let refused = load(&catalog_of(
            kind,
            "[models.profile]\nplacement = { gpu_layers = 99 }",
            "",
        ))
        .unwrap_err()
        .to_string();
        assert_eq!(
            refused,
            format!("model `m`: {family} has no option for the typed knob `placement.gpu_layers`")
        );
    }
    // The KV type is Strata's `--kv`; PolyStrata has no KV option, and a pair of types has no
    // spelling in an engine that takes one.
    assert!(load(&catalog_of("strata", "[models.profile]\nkv = \"int8\"", "")).is_ok());
    let refused = load(&catalog_of(
        "polystrata",
        "[models.profile]\nkv = \"int8\"",
        "",
    ))
    .unwrap_err()
    .to_string();
    assert_eq!(
        refused,
        "model `m`: PolyStrata has no option for the typed knob `kv.k`"
    );
    let pair = "[models.profile]\nkv = { k = \"int8\", v = \"q4_0\" }";
    let refused = load(&catalog_of("strata", pair, ""))
        .unwrap_err()
        .to_string();
    assert!(
        refused.starts_with("model `m`: Strata has no option for the typed knob `kv"),
        "{refused}"
    );
    // The projector: the engines that load one only with `--vision` have nothing to switch off
    // without it, and PolyStrata has no option for it.
    let off = "[models.profile]\nvision = { projector = \"off\" }";
    let refused = load(&catalog_of("strata", off, "\"--vision\""))
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("contradicts the raw option `--vision`"),
        "{refused}"
    );
    assert!(load(&catalog_of("strata", off, "")).is_ok());
    let refused = load(&catalog_of("polystrata", off, ""))
        .unwrap_err()
        .to_string();
    assert_eq!(
        refused,
        "model `m`: PolyStrata has no option for the typed knob `vision.projector`"
    );
}

#[test]
fn a_typed_value_the_option_does_not_take_is_refused_when_the_catalog_loads() {
    // The shared check of the typed values reaches the rows of Strata and PolyStrata: the error
    // names the model, the knob, the value and what the option takes.
    for (kind, profile, said) in [
        ("strata", "slots = 9", "a whole number from 0 to 8"),
        ("polystrata", "slots = 9", "a whole number from 0 to 8"),
        (
            "strata",
            "sampling = { top_k = \"0.5\" }",
            "a whole number from 1 to 64",
        ),
        ("strata", "kv = \"fp16\"", "one of `int8`"),
        (
            "polystrata",
            "prefill_chunk = 5000",
            "a whole number from 1 to 4096",
        ),
    ] {
        let refused = load(&catalog_of(
            kind,
            &format!("[models.profile]\n{profile}"),
            "",
        ))
        .unwrap_err()
        .to_string();
        assert!(
            refused.starts_with("model `m`: "),
            "{kind} {profile}: {refused}"
        );
        assert!(refused.contains(said), "{kind} {profile}: {refused}");
    }
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected bytes are Unix paths; on Windows such a path is not absolute and joins with a backslash"
)]
fn a_typed_draft_model_path_reaches_polystrata_without_its_placeholder() {
    // The loader expands `${model_dir}` in the profile as it does in `args`: PolyStrata's
    // `--draft-model` is a path knob, and its adapter has no placeholder to expand.
    let text = catalog_of(
        "polystrata",
        "[models.profile]\nspeculative = { model = \"${model_dir}/draft.gguf\" }",
        "\"--tokenizer\", \"${model_dir}/tokenizer\"",
    )
    .replace(
        "program = \"/bin/true\"",
        "program = \"/bin/true\"\nruntime_dir = \"/srv/runtime\"",
    );
    let config = load(&text).unwrap();
    let command = launch(&config, "m", "balanced", &[]);
    assert_eq!(
        value_of(&command, "--draft-model"),
        Some("/srv/models/draft.gguf")
    );
    assert_eq!(
        value_of(&command, "--tokenizer"),
        Some("/srv/models/tokenizer")
    );
}

#[test]
fn a_row_edited_in_memory_renders_on_both_adapters() {
    // The render of a profile and arguments that are not in the catalog (what `ib profile set`
    // shows first): neither adapter refuses an edited row any more.
    let root = TempDir::new("strata-render-hypothetical");
    for (kind, config, key) in rows(&root).into_iter().skip(2) {
        let model = config.resolve_model(&key).unwrap();
        let asked = request(&key, "balanced", None, &[]);
        let mut edited = model.args.clone();
        edited.extend(strings(&["--top-k", "7"]));
        // The edited profile states another context than the row in the catalog does.
        let profile = Profile {
            context_per_slot: Some(200_000),
            sampling: Some(Sampling {
                temperature: Some("0.4".into()),
                ..Sampling::default()
            }),
            ..Profile::default()
        };
        let command = adapter(kind)
            .render(&RenderInput {
                profile: &profile,
                raw: &edited,
                resolve: ResolveInput {
                    config: &config,
                    model,
                    request: &asked,
                    build: &EngineBuild::static_for(spec_of(kind)),
                },
            })
            .unwrap_or_else(|error| panic!("{key}: {error}"));
        assert_eq!(value_of(&command, "--max-context"), Some("200000"), "{key}");
        // The typed temperature opens the policy and the edited tail follows it: the row's own
        // `--temperature` comes later and is the one the engine takes.
        assert_eq!(value_of(&command, "--temperature"), Some("0.4"), "{key}");
        let last_temperature = |args: &[String]| {
            args.windows(2)
                .rev()
                .find(|pair| pair[0] == "--temperature")
                .map(|pair| pair[1].clone())
        };
        assert_eq!(
            last_temperature(&command.args),
            last_temperature(&edited),
            "{key}"
        );
        assert_ne!(
            last_temperature(&command.args).as_deref(),
            Some("0.4"),
            "{key}"
        );
        let last_top_k = command
            .args
            .windows(2)
            .rev()
            .find(|pair| pair[0] == "--top-k");
        assert_eq!(last_top_k.map(|pair| pair[1].as_str()), Some("7"), "{key}");
    }
}

/// The fixture's split model (`strata-fixture/model-0000N-of-00002.gguf`) rewritten as two
/// GGUF shards, the per-layer token-embedding table in shard `table` (0 for none).
fn split_with_table(config: &Config, table: u32) -> std::path::PathBuf {
    use crate::testkit::gguf::Gguf;
    let dir = config.settings.model_dir.join("strata-fixture");
    for index in 1..=2 {
        let mut shard = Gguf::new().tensor("blk.0.attn_q.weight", &[8, 8], 1, 0);
        if index == table {
            shard = shard.tensor("per_layer_token_embd.weight", &[8, 8], 1, 0);
        }
        std::fs::write(
            dir.join(format!("model-{index:05}-of-00002.gguf")),
            shard.bytes(),
        )
        .unwrap();
    }
    dir.join("model-00002-of-00002.gguf")
}

#[test]
fn a_split_model_gets_the_shard_that_holds_its_table_and_only_that_one() {
    let root = TempDir::new("strata-ple-shard");
    let config = strata_config(&root);
    let second = split_with_table(&config, 2);
    let command = launch(&config, STRATA_KEY, "balanced", &[]);
    let expected = second.display().to_string();
    assert_eq!(value_of(&command, "--ple-shard"), Some(expected.as_str()));

    // A table in the first shard (Swift) and a stated shard render as they always did.
    split_with_table(&config, 1);
    let command = launch(&config, STRATA_KEY, "balanced", &[]);
    assert_eq!(count_of(&command, "--ple-shard"), 0);
    split_with_table(&config, 2);
    let command = launch(&config, STRATA_KEY, "balanced", &["--ple-shard", &expected]);
    assert_eq!(count_of(&command, "--ple-shard"), 1);

    split_with_table(&config, 0);
    let error = build_command(&config, &request(STRATA_KEY, "balanced", None, &[])).unwrap_err();
    assert!(
        matches!(error, LaunchError::PleTableNotFound { shards: 2, .. }),
        "{error:?}"
    );
}

#[test]
fn a_row_without_a_reserve_launches_with_the_setups_floor_and_a_stated_one_wins() {
    // N2 of build A's acceptance, Strata's side: a row of an older build or a hand-written one
    // names no `--vram-reserve-mib`, and the launch left the card to the engine.
    let root = TempDir::new("strata-least-reserve");
    let mut config = strata_config(&root);
    let model = model_mut(&mut config, STRATA_KEY);
    let mut bare = Vec::new();
    let mut words = model.args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--vram-reserve-mib" | "--image-max-tokens" => {
                words.next();
            }
            "--vision" => {}
            _ => bare.push(word.clone()),
        }
    }
    model.args = bare;
    model.mmproj = None;
    let command = launch(&config, STRATA_KEY, "balanced", &[]);
    assert_eq!(count_of(&command, "--vram-reserve-mib"), 1);
    assert_eq!(value_of(&command, "--vram-reserve-mib"), Some("2717"));
    assert_eq!(
        command
            .env
            .iter()
            .find(|(name, _)| name == "STRATA_PLE_AUTO_RAM"),
        Some(&("STRATA_PLE_AUTO_RAM".to_owned(), "0".to_owned()))
    );

    let stated = launch(
        &config,
        STRATA_KEY,
        "balanced",
        &["--vram-reserve-mib", "1500"],
    );
    assert_eq!(count_of(&stated, "--vram-reserve-mib"), 1);
    assert_eq!(value_of(&stated, "--vram-reserve-mib"), Some("1500"));
}
