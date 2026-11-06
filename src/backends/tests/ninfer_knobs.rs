//! NInfer's knob rows against the pinned commands and against the two options its adapter writes
//! itself. The pinned commands go through the route of `knob_readings`, which asserts that the
//! readings of the sources equal the readings of the command, field by field (`--max-context` and
//! `--kv-capacity` among them, whose occurrences the adapter takes out of every source and writes
//! once); this module adds the exact readings and what the pool and the context refusals say.
//!
//! The server reads `--flag value` only, so the rows of the all-rows case use that form, except
//! for the two options the adapter reads in the inline form too.

use super::knob_readings::{take_plans, through_the_readings, written};
use super::{Build, Case, catalog, model_mut, ninfer_cases, request, strings};
use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineBuild;
use crate::backend_kind::knobs::{Knob, ValueRule};
use crate::backends::adapter::{RenderInput, ResolveInput, adapter};
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::launch::knobs::{KnobSource, Reading};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{LaunchError, LaunchRequest, SERVER_INT_MAX};
use crate::launcher::build_command;
use crate::testkit::TempDir;

const KEY: &str = "ninfer-test";

fn resolve(config: &Config, request: &LaunchRequest) -> Result<LaunchPlan, LaunchError> {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        request,
        LaunchRole::Preview,
    )
}

/// A row, a preset and a request that between them state every one of the nineteen rows. The
/// temperature is stated twice (the request's counts), and the two options the adapter writes are
/// stated by different sources.
fn all_rows_case(root: &TempDir, build: Build) -> Case {
    let mut config = catalog(root);
    model_mut(&mut config, KEY).args = strings(&[
        "--kv-capacity",
        "16384",
        "--max-concurrency",
        "4",
        "--kv-dtype",
        "nvfp4",
        "--spec",
        "mtp",
        "--draft-tokens",
        "3",
        "--lm-head-draft",
        "--no-thinking",
        "--default-thinking-budget",
        "2048",
        "--temperature",
        "0.70",
        "--top-p",
        "0.95",
        "--top-k",
        "20",
        "--min-p",
        "0.05",
    ]);
    config.presets.insert(
        "all".into(),
        strings(&[
            "--prefill-chunk",
            "1024",
            "--default-max-tokens",
            "8192",
            "--vision",
        ]),
    );
    let extra = [
        "--max-context=6000",
        "--preserve-thinking",
        "--presence-penalty",
        "1.5",
        "--temperature",
        "0.20",
        "--frequency-penalty",
        "-0.5",
    ];
    (
        "ninfer all rows",
        build(&config, &request(KEY, "all", None, &extra)),
    )
}

#[test]
fn ninfer_readings_equal_built_readings_for_the_pinned_commands() {
    let root = TempDir::new("ninfer-knob-readings");
    take_plans();
    let route: Build = through_the_readings;
    let mut cases: Vec<Case> = ninfer_cases(&root, route);
    assert_eq!(cases.len(), 4);
    cases.push(all_rows_case(&root, route));
    assert!(cases.iter().all(|(_, command)| command.is_ok()));
    // The checks are inside the route: it ran once per case.
    let raw = |field, value| written(field, value, KnobSource::Raw);
    let defaults = vec![
        raw("ceiling", "4096"),
        written("kv_pool", "4096", KnobSource::Default),
    ];
    assert_eq!(
        take_plans(),
        [
            // The row's `context` is the ceiling; nothing sizes the pool, so it is the ceiling.
            defaults.clone(),
            // The request's `--max-context=3072` and the preset's pool beat the row's.
            vec![
                written("ceiling", "3072", KnobSource::Request),
                written("kv_pool", "auto", KnobSource::Preset),
            ],
            vec![
                raw("ceiling", "4096"),
                written("kv_pool", "9000", KnobSource::Preset),
            ],
            defaults,
            vec![
                written("ceiling", "6000", KnobSource::Request),
                raw("kv_pool", "16384"),
                raw("count", "4"),
                raw("dtype", "nvfp4"),
                raw("method", "mtp"),
                raw("draft_tokens", "3"),
                raw("lm_head_draft", "on"),
                raw("mode", "off"),
                written("preserve", "on", KnobSource::Request),
                raw("budget", "2048"),
                written("temperature", "0.20", KnobSource::Request),
                raw("top_p", "0.95"),
                raw("top_k", "20"),
                raw("min_p", "0.05"),
                written("presence_penalty", "1.5", KnobSource::Request),
                written("frequency_penalty", "-0.5", KnobSource::Request),
                written("enabled", "on", KnobSource::Preset),
                written("tokens", "8192", KnobSource::Preset),
                written("tokens", "1024", KnobSource::Preset),
            ],
        ]
    );
}

/// The field, value and source of each reading.
fn triples(readings: &[Reading]) -> Vec<(&'static str, String, KnobSource)> {
    readings
        .iter()
        .map(|reading| (reading.field, reading.value.clone(), reading.source))
        .collect()
}

#[test]
fn a_value_the_adapter_replaces_is_dropped_and_an_equal_one_is_not() {
    let root = TempDir::new("ninfer-knob-dropped");
    let mut config = catalog(&root);
    model_mut(&mut config, KEY).args = strings(&[
        "--max-context",
        "2048",
        "--kv-capacity=4096",
        "--profile",
        "fast",
    ]);
    config
        .presets
        .insert("ni".into(), strings(&["--kv-capacity", "auto"]));
    let plan = resolve(&config, &request(KEY, "ni", None, &["--max-context=3072"])).unwrap();
    // No note says so: the register has none for NInfer.
    assert!(plan.precedence().is_empty());
    // The row's 2048 and 4096 are gone from the command: the request and the preset beat them.
    assert_eq!(
        triples(&plan.knobs().dropped),
        [
            written("ceiling", "2048", KnobSource::Raw),
            written("kv_pool", "4096", KnobSource::Raw),
        ]
    );
    // A lower source that states the very value that counts loses nothing.
    let plan = resolve(&config, &request(KEY, "ni", None, &["--max-context=2048"])).unwrap();
    assert_eq!(
        triples(&plan.knobs().dropped),
        [written("kv_pool", "4096", KnobSource::Raw)]
    );
    assert_eq!(
        triples(&plan.knobs().readings),
        [
            written("ceiling", "2048", KnobSource::Request),
            written("kv_pool", "auto", KnobSource::Preset),
        ]
    );
}

/// The rows live below the launch layer, so their integer limits are written there once by name;
/// they are the limits the adapter checks and the server's.
#[test]
fn the_integer_limits_of_the_rows_are_the_limits_the_adapter_checks() {
    let upper_bound = |knob, field| {
        let rows = BackendKind::NInfer.spec().knobs;
        match rows
            .iter()
            .find(|decl| (decl.knob, decl.field) == (knob, field))
        {
            Some(decl) => match decl.value {
                ValueRule::UInt { max, .. } => max,
                other => panic!("{field} is {other:?}"),
            },
            None => panic!("no row {field}"),
        }
    };
    let int_max = Some(u64::from(SERVER_INT_MAX));
    assert_eq!(upper_bound(Knob::Slots, "ceiling"), int_max);
    assert_eq!(upper_bound(Knob::MaxOutputTokens, "tokens"), int_max);
    assert_eq!(upper_bound(Knob::PrefillChunk, "tokens"), int_max);
    assert_eq!(
        upper_bound(Knob::Reasoning, "budget"),
        Some(u64::from(u32::MAX))
    );
}

/// An option that no row lists has no reading and stays in the command where it was written; the
/// look-alikes of a listed option are not it (`--chunk` is not `--prefill-chunk`).
#[test]
fn options_without_a_row_have_no_reading_and_reach_the_command_untouched() {
    let root = TempDir::new("ninfer-knob-unlisted");
    let mut config = catalog(&root);
    let own = [
        "--chunk",
        "4096",
        "--seed",
        "7",
        "--greedy",
        "--profile",
        "fast",
    ];
    model_mut(&mut config, KEY).args = strings(&own);
    let plan = resolve(
        &config,
        &request(KEY, "balanced", None, &["--log-level", "debug"]),
    )
    .unwrap();
    assert_eq!(
        triples(&plan.knobs().readings),
        [
            written("ceiling", "4096", KnobSource::Raw),
            written("kv_pool", "4096", KnobSource::Default),
        ]
    );
    let written = [&own[..], &["--log-level", "debug"][..]].concat();
    let args = &plan.built().args;
    assert_eq!(args[args.len() - written.len()..], strings(&written)[..]);
}

/// What the adapter says when the pool is smaller than the context: the same text whichever source
/// states which, and the value that counts is the one checked.
#[test]
fn kv_capacity_below_the_context_is_refused_with_the_same_text() {
    let root = TempDir::new("ninfer-knob-pool");
    let refused = |row: &[&str], preset: &[&str], extra: &[&str], capacity: u32, context: u32| {
        let mut config = catalog(&root);
        model_mut(&mut config, KEY).args = strings(row);
        config.presets.insert("pool".into(), strings(preset));
        let asked = request(KEY, "pool", None, extra);
        let text = format!(
            "NInfer `--kv-capacity` ({capacity}) must be at least `--max-context` ({context})"
        );
        // Through the registry, and through the launcher that wraps it in a plan.
        let model = config.resolve_model(KEY).unwrap();
        let build = EngineBuild::static_for(BackendKind::NInfer.spec());
        let input = ResolveInput {
            config: &config,
            model,
            request: &asked,
            build: &build,
        };
        let direct = adapter(BackendKind::NInfer)
            .render(&RenderInput::of(input))
            .unwrap_err();
        let planned = build_command(&config, &asked).unwrap_err();
        assert!(
            matches!(
                direct,
                LaunchError::NInferKvTooSmall { capacity: pool, context: window }
                    if (pool, window) == (capacity, context)
            ),
            "{direct:?}"
        );
        assert_eq!(direct.to_string(), text);
        assert_eq!(planned.to_string(), text);
    };
    // Each source can state the pool; the row's context is 4096.
    refused(&["--kv-capacity", "100"], &[], &[], 100, 4096);
    refused(&[], &["--kv-capacity", "100"], &[], 100, 4096);
    refused(&[], &[], &["--kv-capacity=100"], 100, 4096);
    // The context can be the larger one: it comes from any source too.
    refused(
        &["--kv-capacity", "4096"],
        &[],
        &["--max-context", "8192"],
        4096,
        8192,
    );
    refused(
        &["--kv-capacity=2048", "--max-context=2049"],
        &[],
        &[],
        2048,
        2049,
    );
    // The value that counts is checked, not the lowest: the request's pool beats the row's.
    refused(
        &["--kv-capacity", "9000"],
        &[],
        &["--kv-capacity", "100"],
        100,
        4096,
    );
    // A pool that is the context, a larger one and `auto` are fine.
    for pool in ["4096", "9000", "auto"] {
        let mut config = catalog(&root);
        model_mut(&mut config, KEY).args = strings(&["--kv-capacity", pool]);
        assert!(build_command(&config, &request(KEY, "balanced", None, &[])).is_ok());
    }
}
