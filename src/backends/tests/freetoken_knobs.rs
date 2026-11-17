//! FreeToken's knob rows against the pinned commands, and the `gpu` host setting its adapter
//! fills in. The pinned commands go through the route of `knob_readings`, which asserts that the
//! readings of the sources equal the readings of the command; this module adds the exact readings,
//! the slot count that reads four without a source stating it, and what the host's GPU does and
//! does not touch.
//!
//! `argparse` reads `--opt=value`, so the all-rows case uses that form once.

use super::knob_readings::{take_plans, through_the_readings, written};
use super::{Build, Case, catalog, freetoken_cases, model_mut, request, strings};
use crate::backend_kind::BackendKind;
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::launch::knobs::KnobSource;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{LaunchCommand, LaunchRequest};
use crate::launcher::build_command;
use crate::testkit::TempDir;

const KEY: &str = "freetoken-test";

fn plan_of(config: &Config, request: &LaunchRequest) -> LaunchPlan {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        request,
        LaunchRole::Preview,
    )
    .unwrap()
}

fn with_gpu(mut config: Config, gpu: u32) -> Config {
    config.host.gpu = Some(gpu);
    config
}

/// A row, a preset and a request that between them state every one of the eight rows. The slot
/// count is stated twice (the request's counts), and the strategy is written in the deprecated
/// spelling `argparse` still maps to `--moe-strategy`.
fn all_rows_case(root: &TempDir, build: Build) -> Case {
    let mut config = catalog(root);
    model_mut(&mut config, KEY).args = strings(&[
        "--max-running-requests",
        "8",
        "--moe-strategy",
        "offload",
        "--moe-cache-size",
        "64",
        "--memory-ratio",
        "0.85",
        "--ple-backend",
        "pinned",
        "--max-prefill-length",
        "4096",
        "--max-output-tokens",
        "8192",
        "--reasoning-parser",
        "qwen3",
    ]);
    config
        .presets
        .insert("all".into(), strings(&["--moe-backend", "hybrid"]));
    let extra = ["--max-extend-length=2048", "--max-running-requests", "16"];
    (
        "freetoken all rows",
        build(&config, &request(KEY, "all", None, &extra)),
    )
}

#[test]
fn freetoken_readings_equal_built_readings_for_the_pinned_commands() {
    let root = TempDir::new("freetoken-knob-readings");
    take_plans();
    let route: Build = through_the_readings;
    let mut cases: Vec<Case> = freetoken_cases(&root, route);
    assert_eq!(cases.len(), 2);
    cases.push(all_rows_case(&root, route));
    assert!(cases.iter().all(|(_, command)| command.is_ok()));
    // The checks are inside the route: it ran once per case.
    let raw = |field, value| written(field, value, KnobSource::Raw);
    // The context is the row's own key, which the adapter writes (twice) and the readings carry.
    let context = written("ceiling", "4096", KnobSource::Raw);
    let four = vec![context.clone(), written("count", "4", KnobSource::Default)];
    assert_eq!(
        take_plans(),
        [
            // Nothing states the slot count: the engine runs four.
            four.clone(),
            four,
            vec![
                context,
                written("count", "16", KnobSource::Request),
                written("moe_strategy", "hybrid", KnobSource::Preset),
                raw("moe_cache_size", "64"),
                raw("memory_ratio", "0.85"),
                raw("ple_backend", "pinned"),
                written("tokens", "2048", KnobSource::Request),
                raw("tokens", "8192"),
                raw("parser", "qwen3"),
            ],
        ]
    );
}

#[test]
fn freetoken_slots_reading_defaults_to_four_without_changing_parallel_slots() {
    let root = TempDir::new("freetoken-slots");
    let config = catalog(&root);
    let count = |plan: &LaunchPlan| {
        plan.knobs()
            .readings
            .iter()
            .filter(|reading| reading.field == "count")
            .map(|reading| (reading.value.clone(), reading.source))
            .collect::<Vec<_>>()
    };
    let unstated = plan_of(&config, &request(KEY, "balanced", None, &[]));
    assert_eq!(count(&unstated), [("4".to_owned(), KnobSource::Default)]);
    // The default is a reading, not a command-line fact: the plan's facts do not carry it.
    assert!(
        unstated
            .facts()
            .knobs
            .iter()
            .all(|knob| knob.field != "count"),
        "the default count is a reading, not a fact of the command"
    );

    let stated = plan_of(
        &config,
        &request(KEY, "balanced", None, &["--max-running-requests", "8"]),
    );
    assert_eq!(count(&stated), [("8".to_owned(), KnobSource::Request)]);

    // What the published slots say is what it was: FreeToken declares no parallel-slots option, so
    // an unstated count and a stated one both publish none.
    assert!(
        BackendKind::FreeToken
            .capabilities()
            .parallel_slots
            .is_none()
    );
    for plan in [&unstated, &stated] {
        assert_eq!(plan.facts().slots.parallel_slots, None);
        assert_eq!(plan.facts().slots.slot_context, None);
    }
}

/// Where the adapter puts `--gpu`: right after the context pair it owns, before the row's
/// arguments.
fn gpu_position(command: &LaunchCommand) -> Option<usize> {
    command.args.iter().position(|arg| arg == "--gpu")
}

#[test]
fn gpu_host_setting_adds_the_option_only_when_the_launch_has_none() {
    let root = TempDir::new("freetoken-gpu");
    let plain = catalog(&root);
    let hosted = with_gpu(catalog(&root), 1);
    let ask = |config: &Config, extra: &[&str]| {
        build_command(config, &request(KEY, "balanced", None, extra)).unwrap()
    };

    // Set and not carried: added once, after `--num-tokens <context>`, and nothing else moves.
    let base = ask(&plain, &[]);
    assert_eq!(gpu_position(&base), None);
    let added = ask(&hosted, &[]);
    let at = gpu_position(&added).unwrap();
    assert_eq!(added.args[at - 2], "--num-tokens");
    assert_eq!(added.args[at + 1], "1");
    let mut without = added.args;
    without.drain(at..at + 2);
    assert_eq!(without, base.args);

    // Carried by the row (also as the abbreviation `argparse` accepts), the preset (inline form)
    // or the request: left exactly as written.
    let mut by_row = catalog(&root);
    model_mut(&mut by_row, KEY).args = strings(&["--gpu", "0"]);
    let mut by_abbreviation = catalog(&root);
    model_mut(&mut by_abbreviation, KEY).args = strings(&["--gp", "0"]);
    let mut by_preset = catalog(&root);
    by_preset
        .presets
        .insert("pick".into(), strings(&["--gpu=2"]));
    for (name, config, preset, extra) in [
        ("row", by_row, "balanced", vec![]),
        ("abbreviation", by_abbreviation, "balanced", vec![]),
        ("preset", by_preset, "pick", vec![]),
        ("request", catalog(&root), "balanced", vec!["--gpu", "3"]),
    ] {
        let asked = request(KEY, preset, None, &extra);
        let unhosted = build_command(&config, &asked).unwrap();
        let hosted = build_command(&with_gpu(config, 1), &asked).unwrap();
        assert_eq!(hosted.args, unhosted.args, "{name}");
        let carried = hosted.args.iter().filter(|arg| arg.starts_with("--gp"));
        assert_eq!(carried.count(), 1, "{name}");
    }

    // The host's GPU is no knob: the readings of the plan are the same with it.
    let asked = request(KEY, "balanced", None, &[]);
    assert_eq!(
        plan_of(&hosted, &asked).knobs().readings,
        plan_of(&plain, &asked).knobs().readings
    );
}

#[test]
fn the_gpu_host_setting_reaches_no_other_engine() {
    let root = TempDir::new("freetoken-gpu-others");
    for key in ["llama-test", "vllm-test", "ninfer-test"] {
        let asked = request(key, "balanced", None, &[]);
        let plain = build_command(&catalog(&root), &asked).unwrap();
        let hosted = build_command(&with_gpu(catalog(&root), 1), &asked).unwrap();
        assert_eq!(hosted, plain, "{key}");
    }
}
