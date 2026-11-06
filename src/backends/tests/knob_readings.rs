//! Knob readings of a launch plan against the pinned commands. What the sources of a launch say
//! (the row, the preset and the request as the adapter passes them on), merged, equals what the
//! command the adapter built says, field by field and value by value; the only readings a source
//! did not state are the ones an adapter declares it adds itself (`ADAPTER_OWNED`: NInfer's pool)
//! and the defaults of the rows (`KnobDecl::default`: FreeToken's four slots). The values keep
//! the spelling they were written in, and an engine without knob rows reads nothing.
//!
//! The pinned vLLM commands state few knobs, so the module adds its own vLLM row that states all
//! seven in mixed spellings across the row and the request, and runs it through the same route as
//! the pinned ones. Other cases carry a knob flag in a preset that the adapter does not pass on.
//!
//! Task 28 reuses the route: it adds its engine's `ADAPTER_OWNED` fields, and the pinned commands
//! of its adapter go through it. NInfer's (Task 20), FreeToken's (Task 21) and llama.cpp's (Task
//! 23) are checked further in `ninfer_knobs`, `freetoken_knobs` and `llama_knobs`; the shared
//! test below covers every engine, so their route entries are here.

use super::{Build, Case, all_cases_with, catalog, model_mut, request, strings, vllm_cases};
use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineBuild;
use crate::backend_kind::knobs::{Knob, KnobDecl};
use crate::backends::adapter::{PassedOn, ResolveInput, adapter};
use crate::backends::builds::EngineBuilds;
use crate::config::{Config, ModelConfig};
use crate::launch::argv::{CONTEXT_OPTIONS, last_option_value, option_value};
use crate::launch::knobs::{KnobSource, Reading, RowKeys, Sources, merge, read_source, values_of};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use crate::testkit::TempDir;
use std::cell::RefCell;
use std::path::Path;

/// The knob fields an adapter states itself when no source does. The built command carries a
/// reading for them that no source stated, and the plan reads it with source `Default`. vLLM's
/// context was one until its row context became a key (`RowKey::Context`) of the declaration.
/// NInfer makes its KV pool as large as the context when no source sizes it.
const ADAPTER_OWNED: &[(BackendKind, Knob, &str)] =
    &[(BackendKind::NInfer, Knob::Slots, "kv_pool")];

type Seen = Vec<(&'static str, String, KnobSource)>;

thread_local! {
    static PLANS: RefCell<Vec<Seen>> = const { RefCell::new(Vec::new()) };
}

fn seen(readings: &[Reading]) -> Seen {
    readings
        .iter()
        .map(|reading| (reading.field, reading.value.clone(), reading.source))
        .collect()
}

pub(super) fn written(
    field: &'static str,
    value: &str,
    source: KnobSource,
) -> (&'static str, String, KnobSource) {
    (field, value.to_owned(), source)
}

fn resolve(config: &Config, request: &LaunchRequest) -> Result<LaunchPlan, LaunchError> {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        request,
        LaunchRole::Preview,
    )
}

/// The sources of a launch as the plan reads them: what the adapter passes on of each, and the
/// row's keys, with the projector as the path the command names.
fn sources_of<'a>(
    model: &'a ModelConfig,
    passed: &'a PassedOn,
    whole: [&'a [String]; 2],
    mmproj: Option<&'a str>,
) -> Sources<'a> {
    let [preset, request] = whole;
    Sources {
        row_args: passed.row.as_deref().unwrap_or(&model.args),
        row_keys: RowKeys {
            context: Some(model.context),
            mmproj,
        },
        preset: passed.preset.as_deref().unwrap_or(preset),
        request: passed.request.as_deref().unwrap_or(request),
        ..Sources::default()
    }
}

/// The `--max-model-len` the vLLM adapter must end up with, worked out from the catalog alone: the
/// last one the row or the request writes (either spelling), else the context option of the
/// preset, else the row's context.
fn expected_vllm_ceiling(
    model: &ModelConfig,
    request: &LaunchRequest,
    preset: &[String],
) -> String {
    let own: Vec<String> = [model.args.as_slice(), request.extra_args.as_slice()].concat();
    last_option_value(&own, &["--max-model-len", "--max_model_len"])
        .or_else(|| {
            option_value(preset, &CONTEXT_OPTIONS).filter(|text| text.parse::<u32>().is_ok())
        })
        .unwrap_or_else(|| model.context.to_string())
}

/// The `--max-context` the NInfer adapter must end up with, worked out from the catalog alone: the
/// request's, else the preset's, else the row's argument, else the row's context.
fn expected_ninfer_ceiling(
    model: &ModelConfig,
    request: &LaunchRequest,
    preset: &[String],
) -> String {
    [request.extra_args.as_slice(), preset, model.args.as_slice()]
        .iter()
        .find_map(|args| last_option_value(args, &["--max-context"]))
        .unwrap_or_else(|| model.context.to_string())
}

/// The context llama.cpp must end up with, worked out from the catalog alone: the first context
/// option of the request, else of the preset, when that is a number; the row's context otherwise
/// (an unparsable request value hides a valid preset one).
fn expected_llama_context(
    model: &ModelConfig,
    request: &LaunchRequest,
    preset: &[String],
) -> String {
    option_value(&request.extra_args, &CONTEXT_OPTIONS)
        .or_else(|| option_value(preset, &CONTEXT_OPTIONS))
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(model.context)
        .to_string()
}

/// The field and the value of the context a launch of `kind` must end up with, worked out from
/// the catalog alone; `None` for an engine whose rows do not read one.
fn expected_ceiling(
    kind: BackendKind,
    model: &ModelConfig,
    request: &LaunchRequest,
    preset: &[String],
) -> Option<(&'static str, String)> {
    match kind {
        BackendKind::LlamaCpp => Some(("context", expected_llama_context(model, request, preset))),
        BackendKind::Vllm => Some(("ceiling", expected_vllm_ceiling(model, request, preset))),
        BackendKind::NInfer => Some(("ceiling", expected_ninfer_ceiling(model, request, preset))),
        _ => None,
    }
}

/// The options an adapter writes itself, once, from the highest source that states them, and takes
/// out of every source: the field each reads and the flag.
const WRITTEN_ONCE: &[(BackendKind, &str, &str)] = &[
    (BackendKind::NInfer, "ceiling", "--max-context"),
    (BackendKind::NInfer, "kv_pool", "--kv-capacity"),
    (
        BackendKind::PolyStrata,
        "expert_profile_seed",
        "--expert-profile-seed",
    ),
];

/// A value as the command names it: PolyStrata resolves a seed under the runtime directory, the
/// others write what the source wrote.
fn named_by_command(kind: BackendKind, runtime: Option<&Path>, value: String) -> String {
    match (kind, runtime) {
        (BackendKind::PolyStrata, Some(root)) if !Path::new(&value).is_absolute() => {
            root.join(&value).display().to_string()
        }
        _ => value,
    }
}

/// What a source states that the adapter does not carry, worked out from the catalog alone. NInfer
/// writes `--max-context` and `--kv-capacity` itself, and PolyStrata the seed of its learned
/// profile, each from the highest source that states it (the request, then the preset, then the
/// row), and takes it out of every source: a lower source that states another value has it
/// dropped. Nothing else of any engine is dropped.
fn expected_dropped(
    kind: BackendKind,
    (model, request, preset): (&ModelConfig, &LaunchRequest, &[String]),
    runtime: Option<&Path>,
) -> Seen {
    let lists = [
        (model.args.as_slice(), KnobSource::Raw),
        (preset, KnobSource::Preset),
        (request.extra_args.as_slice(), KnobSource::Request),
    ];
    let mut dropped = Seen::new();
    for (_, field, flag) in WRITTEN_ONCE.iter().filter(|(owner, ..)| *owner == kind) {
        let stated: Vec<(String, KnobSource)> = lists
            .iter()
            .filter_map(|(args, source)| {
                let value = last_option_value(args, &[flag])?;
                Some((named_by_command(kind, runtime, value), *source))
            })
            .collect();
        let Some((winner, _)) = stated.last().cloned() else {
            continue;
        };
        for (value, source) in &stated {
            if *value != winner {
                dropped.push(written(field, value, *source));
            }
        }
    }
    dropped
}

/// The readings of one field, in order.
fn of_field<'a>(readings: &'a [Reading], decl: &KnobDecl) -> Vec<&'a Reading> {
    let is_field = |reading: &&Reading| (reading.knob, reading.field) == (decl.knob, decl.field);
    readings.iter().filter(is_field).collect()
}

fn values<'a>(readings: &[&'a Reading]) -> Vec<&'a str> {
    readings
        .iter()
        .map(|reading| reading.value.as_str())
        .collect()
}

/// What the module compares for one field: the plan's readings, the merged sources and the built
/// command's readings.
struct Field<'a> {
    plan: &'a LaunchPlan,
    merged: &'a [Reading],
    built: &'a [Reading],
}

/// One field of a plan against the merged sources and the built command. Exact: the values are
/// equal, each reading has the source that stated it, and only an `ADAPTER_OWNED` field that no
/// source states may be read from `Default`.
fn check_field(decl: &KnobDecl, field: &Field<'_>) {
    let merged = of_field(field.merged, decl);
    let built = of_field(field.built, decl);
    let read = of_field(&field.plan.knobs().readings, decl);
    let kind = field.plan.built().backend;
    let owned = ADAPTER_OWNED.contains(&(kind, decl.knob, decl.field));
    let key = &field.plan.built().model_key;
    if let (true, Some(default)) = (built.is_empty() && merged.is_empty(), decl.default) {
        // What the engine does when nothing states the field is a reading of its own.
        assert_eq!(values(&read), [default], "{key}: {}", decl.field);
        assert!(
            read.iter().all(|r| r.source == KnobSource::Default),
            "{key}"
        );
        return;
    }
    assert_eq!(values(&read), values(&built), "{key}: {}", decl.field);
    if owned && merged.is_empty() {
        // No source states it: the adapter does, and the plan says so.
        assert!(
            read.iter().all(|r| r.source == KnobSource::Default),
            "{key}"
        );
        return;
    }
    // A reading that a source stated is the command's, with that source, and never `Default`.
    assert_eq!(values(&merged), values(&built), "{key}: {}", decl.field);
    for (read, stated) in read.iter().zip(&merged) {
        assert_eq!(read.source, stated.source, "{key}: {}", decl.field);
    }
}

/// The route of a case through the plan, asserting what the module is about, and recording the
/// plan's readings. Returns the built command, which the shared table pins like any other route.
pub(super) fn through_the_readings(
    config: &Config,
    request: &LaunchRequest,
) -> Result<LaunchCommand, LaunchError> {
    let plan = resolve(config, request)?;
    let model = config.resolve_model(&request.model)?;
    let spec = plan.spec();
    // The preset as the adapter passes it on is what the sources state of it.
    let build = EngineBuild::static_for(spec);
    let input = ResolveInput {
        config,
        model,
        request,
        build: &build,
    };
    let passed = adapter(plan.built().backend).passed_on(&input);
    let mmproj = model
        .mmproj_path(&config.settings.model_dir)
        .map(|path| path.display().to_string());
    let whole = [input.preset(), request.extra_args.as_slice()];
    let sources = sources_of(model, &passed, whole, mmproj.as_deref());
    let merged = merge(spec, &sources).readings;
    let built = read_source(spec, &plan.built().args, KnobSource::Default);
    let field = Field {
        plan: &plan,
        merged: &merged,
        built: &built,
    };
    for decl in spec.knobs {
        check_field(decl, &field);
    }
    let kind = plan.built().backend;
    if let Some((name, expected)) = expected_ceiling(kind, model, request, input.preset()) {
        // The oracle: the context is worked out from the catalog, not from the sources.
        let ceiling = spec.knobs.iter().find(|decl| decl.field == name);
        let read = ceiling.map(|decl| of_field(&plan.knobs().readings, decl));
        assert_eq!(read.as_deref().map(values), Some(vec![expected.as_str()]));
    }
    assert_eq!(
        seen(&plan.knobs().dropped),
        expected_dropped(
            kind,
            (model, request, input.preset()),
            config
                .backend_runtime(model)
                .ok()
                .and_then(|runtime| runtime.runtime_dir.as_deref())
        ),
        "{}",
        plan.built().model_key
    );
    // Only llama.cpp's adapter has notes of its own to give here, and none of them is printed.
    let notes = &plan.knobs().precedence;
    assert!(notes.iter().all(|note| !note.is_printed()), "{notes:?}");
    assert!(kind == BackendKind::LlamaCpp || notes.is_empty());
    // The facts follow from the built command alone and carry no source.
    assert_eq!(plan.facts().knobs, values_of(spec, &plan.built().args));
    PLANS.with(|plans| plans.borrow_mut().push(seen(&plan.knobs().readings)));
    Ok(plan.built().clone())
}

pub(super) fn take_plans() -> Vec<Seen> {
    PLANS.with(|plans| std::mem::take(&mut *plans.borrow_mut()))
}

fn vllm_row_request(preset: &str, extra: &[&str]) -> LaunchRequest {
    request("vllm-test", preset, None, extra)
}

const JSON: &str = r#"{"method":"mtp","num_speculative_tokens":2}"#;

/// The sixth vLLM case: a row and a request that state all seven fields, mixed spellings, one
/// field twice (the request's value wins), one with the underscore form the adapter does not
/// recognise as its own (so it adds its default first and the row's later value wins).
fn all_rows_case(root: &TempDir, build: Build) -> Case {
    let mut config = catalog(root);
    model_mut(&mut config, "vllm-test").args = strings(&[
        "--max_model_len",
        "32k",
        "--max-num-seqs=64",
        "--kv-cache-dtype",
        "fp8",
        "--max-num-batched-tokens",
        "8192",
        "--generation-config",
        "vllm",
    ]);
    let extra = [
        "--speculative-config",
        JSON,
        "--reasoning_parser=qwen3",
        "--max-num-seqs",
        "32",
    ];
    (
        "vllm all seven rows",
        build(&config, &vllm_row_request("balanced", &extra)),
    )
}

#[test]
fn vllm_readings_cover_the_pinned_rows_with_written_spelling() {
    let root = TempDir::new("knob-readings-pinned");
    take_plans();
    let route: Build = through_the_readings;
    let mut cases: Vec<Case> = vllm_cases(&root, route);
    assert_eq!(cases.len(), 5);
    cases.push(all_rows_case(&root, route));
    assert!(cases.iter().all(|(_, command)| command.is_ok()));
    let ceiling = |value: &str, source| vec![written("ceiling", value, source)];
    assert_eq!(
        take_plans(),
        [
            // The row's `context` is the default.
            ceiling("4096", KnobSource::Raw),
            // The preset's context option, which the adapter passes on as `--max-model-len`.
            ceiling("8192", KnobSource::Preset),
            // `--max-model-len=2048` of the row: the value after the `=`.
            ceiling("2048", KnobSource::Raw),
            ceiling("4096", KnobSource::Raw),
            ceiling("4096", KnobSource::Raw),
            vec![
                written("ceiling", "32k", KnobSource::Raw),
                written("count", "32", KnobSource::Request),
                written("dtype", "fp8", KnobSource::Raw),
                written("tokens", "8192", KnobSource::Raw),
                written("config", JSON, KnobSource::Request),
                written("defaults", "vllm", KnobSource::Raw),
                written("parser", "qwen3", KnobSource::Request),
            ],
        ]
    );
}

#[test]
fn readings_of_merged_sources_equal_readings_of_the_built_command() {
    let root = TempDir::new("knob-readings-equality");
    take_plans();
    let route: Build = through_the_readings;
    let mut cases = all_cases_with(&root, route);
    assert_eq!(cases.len(), 22);
    cases.push(all_rows_case(&root, route));
    assert!(cases.iter().all(|(_, command)| command.is_ok()));
    // The checks are inside the route: it ran once per case.
    let plans = take_plans();
    assert_eq!(plans.len(), 23);
    // An engine without knob rows reads nothing; its commands are the pinned ones, untouched.
    // One with rows reads at least its context in every pinned case.
    for ((name, command), plan) in cases.iter().zip(&plans) {
        let rows = command
            .as_ref()
            .is_ok_and(|command| !command.backend.spec().knobs.is_empty());
        assert_eq!(plan.is_empty(), !rows, "{name}");
    }
}

#[test]
fn an_ignored_preset_is_never_credited_and_its_options_are_reported() {
    let root = TempDir::new("knob-readings-ignored");
    let mut config = catalog(&root);
    config.presets.insert(
        "parallel".into(),
        strings(&["--max-num-seqs", "16", "--ctx-size=8192"]),
    );
    config
        .presets
        .insert("same".into(), strings(&["--max-num-seqs", "8"]));
    let plan_of = |row: &[&str], preset: &str| {
        let mut config = config.clone();
        model_mut(&mut config, "vllm-test").args = strings(row);
        resolve(&config, &vllm_row_request(preset, &[])).unwrap()
    };
    // The preset's 16 never reaches the command, and its context option does.
    let plan = plan_of(&["--max-num-seqs", "8"], "parallel");
    assert_eq!(
        seen(&plan.knobs().readings),
        [
            written("ceiling", "8192", KnobSource::Preset),
            written("count", "8", KnobSource::Raw)
        ]
    );
    assert!(plan.knobs().dropped.is_empty());
    assert_eq!(plan.precedence().len(), 1);
    // The same value in the ignored preset and in the row: the row's, not the preset's.
    let plan = plan_of(&["--max-num-seqs", "8"], "same");
    assert_eq!(
        seen(&plan.knobs().readings),
        [
            written("ceiling", "4096", KnobSource::Raw),
            written("count", "8", KnobSource::Raw)
        ]
    );
    assert!(plan.knobs().dropped.is_empty());
    // The ignored preset is reported by its option, whatever it is credited with.
    assert_eq!(plan.precedence().len(), 1);
    // Where the row states nothing the knob has no reading at all.
    let plan = plan_of(&[], "parallel");
    assert_eq!(
        seen(&plan.knobs().readings),
        [written("ceiling", "8192", KnobSource::Preset)]
    );
}

#[test]
fn the_facts_do_not_depend_on_where_a_value_came_from() {
    let root = TempDir::new("knob-readings-facts");
    let config = catalog(&root);
    let in_row = |row: &[&str], extra: &[&str]| {
        let mut config = config.clone();
        model_mut(&mut config, "vllm-test").args = strings(row);
        resolve(&config, &vllm_row_request("balanced", extra)).unwrap()
    };
    let from_row = in_row(&["--max-num-seqs", "8"], &[]);
    let from_request = in_row(&[], &["--max-num-seqs", "8"]);
    assert_eq!(from_row.facts().knobs, from_request.facts().knobs);
    assert_ne!(from_row.knobs(), from_request.knobs());
    assert_eq!(from_row.facts().knobs.len(), 2);
    // A plan that has only its command has the same facts and no provenance.
    let bare = LaunchPlan::at_built(
        from_row.spec(),
        std::sync::Arc::new(from_row.build().clone()),
        LaunchRole::Preview,
        from_row.built().clone(),
        from_row.facts().clone(),
    );
    assert_eq!(bare.facts(), from_row.facts());
    assert!(bare.knobs().readings.is_empty());
}
