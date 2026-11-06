//! What the vLLM adapter does with the arguments of a preset, and says so: only a context option
//! survives, as the default of `--max-model-len`, and every other option, and a context option
//! that does not count, is reported on the plan with its reason. The built arguments are the ones
//! the adapter always built.

use super::{catalog, model_mut, request, strings};
use crate::backend_kind::engine::EngineBuild;
use crate::backends::adapter::{PassedOn, ResolveInput, adapter};
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::launch::knobs::{IgnoredBecause, PrecedenceNote};
use crate::launch::plan::{DecorateCtx, LaunchPlan, LaunchRole};
use crate::launch::{LaunchError, LaunchRequest};
use crate::testkit::TempDir;
use crate::units::Port;

fn plan_for(config: &Config, preset: &str, extra: &[&str]) -> Result<LaunchPlan, LaunchError> {
    let request: LaunchRequest = request("vllm-test", preset, None, extra);
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Preview,
    )
}

/// The catalog with the preset `name` set to `args`.
fn with_preset(root: &TempDir, name: &str, args: &[&str]) -> Config {
    let mut config = catalog(root);
    config.presets.insert(name.into(), strings(args));
    config
}

/// The options of the notes of a plan, with the reason of each.
fn ignored(plan: &LaunchPlan) -> Vec<(&str, IgnoredBecause)> {
    plan.precedence()
        .iter()
        .filter_map(|note| match note {
            PrecedenceNote::PresetArgumentIgnored { option, reason, .. } => {
                Some((option.as_str(), reason.clone()))
            }
            // llama.cpp's notes, which a vLLM plan never has.
            _ => None,
        })
        .collect()
}

fn overridden_by(spelling: &str) -> IgnoredBecause {
    IgnoredBecause::OverriddenBy(spelling.to_owned())
}

const VLLM: IgnoredBecause = IgnoredBecause::Backend("vLLM");

/// The built arguments after the adapter's own four options: `--max-model-len` and what follows.
fn tail(plan: &LaunchPlan) -> &[String] {
    &plan.built().args[8..]
}

#[test]
fn vllm_preset_arguments_other_than_context_are_reported_as_ignored() {
    let root = TempDir::new("vllm-precedence-ignored");
    let config = with_preset(&root, "tp", &["--tensor-parallel-size", "2", "-c", "4096"]);
    let plan = plan_for(&config, "tp", &[]).unwrap();
    assert_eq!(ignored(&plan), [("--tensor-parallel-size", VLLM)]);
    assert_eq!(
        plan.precedence()[0],
        PrecedenceNote::PresetArgumentIgnored {
            preset: "tp".into(),
            option: "--tensor-parallel-size".into(),
            reason: VLLM,
        }
    );
    // The arguments are what the adapter built before it reported anything.
    assert_eq!(
        plan.built().args,
        strings(&[
            "serve",
            "example/model",
            "--host",
            "127.0.0.1",
            "--port",
            "8081",
            "--served-model-name",
            "vllm-test",
            "--max-model-len",
            "4096",
        ])
    );
    // The context of the preset, when it differs from the row's, is the one that survives.
    let wider = with_preset(
        &root,
        "wide",
        &["--tensor-parallel-size", "2", "-c", "6000"],
    );
    let plan = plan_for(&wider, "wide", &[]).unwrap();
    assert_eq!(tail(&plan), ["--max-model-len", "6000"]);
    assert_eq!(ignored(&plan), [("--tensor-parallel-size", VLLM)]);
}

#[test]
fn an_empty_preset_reports_nothing() {
    let root = TempDir::new("vllm-precedence-empty");
    let config = catalog(&root);
    let plan = plan_for(&config, "balanced", &[]).unwrap();
    assert!(plan.precedence().is_empty());
    // A preset that states only its context has nothing ignored either.
    let only = with_preset(&root, "ctx", &["--ctx-size=8192"]);
    let plan = plan_for(&only, "ctx", &[]).unwrap();
    assert!(plan.precedence().is_empty());
    assert_eq!(tail(&plan), ["--max-model-len", "8192"]);
}

#[test]
fn each_option_of_a_preset_is_reported_once_whatever_its_form() {
    let root = TempDir::new("vllm-precedence-forms");
    let config = with_preset(
        &root,
        "forms",
        &[
            "--tensor-parallel-size=2",
            "--tensor-parallel-size",
            "4",
            "--max-num-seqs",
            "-1",
            "--enforce-eager",
            "-c",
            "4096",
        ],
    );
    let plan = plan_for(&config, "forms", &[]).unwrap();
    // `-1` is the value of `--max-num-seqs`, not an option, and `-c 4096` is what survives.
    assert_eq!(
        ignored(&plan),
        [
            ("--tensor-parallel-size", VLLM),
            ("--max-num-seqs", VLLM),
            ("--enforce-eager", VLLM),
        ]
    );
}

#[test]
fn a_context_option_that_does_not_count_says_why() {
    let root = TempDir::new("vllm-precedence-reasons");
    // A second context option does not count: the first one does.
    let config = with_preset(&root, "twice", &["-c", "8192", "--ctx-size", "2048"]);
    let plan = plan_for(&config, "twice", &[]).unwrap();
    assert_eq!(ignored(&plan), [("--ctx-size", IgnoredBecause::Repeated)]);
    assert_eq!(tail(&plan), ["--max-model-len", "8192"]);
    // Neither does one that is not a number; the row's context stands.
    let config = with_preset(&root, "words", &["-c", "many"]);
    let plan = plan_for(&config, "words", &[]).unwrap();
    assert_eq!(ignored(&plan), [("-c", IgnoredBecause::NotANumber)]);
    assert_eq!(tail(&plan), ["--max-model-len", "4096"]);
}

#[test]
fn the_row_or_the_request_that_sets_the_context_itself_overrides_the_preset_in_every_spelling() {
    let root = TempDir::new("vllm-precedence-override");
    let config = with_preset(&root, "ctx", &["-c", "8192"]);
    let own = |args: &[&str], extra: &[&str]| {
        let mut config = config.clone();
        model_mut(&mut config, "vllm-test").args = strings(args);
        plan_for(&config, "ctx", extra).unwrap()
    };
    // In the row, as the adapter itself spells it: the preset's context is not even defaulted.
    let plan = own(&["--max-model-len=2048"], &[]);
    assert_eq!(ignored(&plan), [("-c", overridden_by("--max-model-len"))]);
    assert_eq!(tail(&plan), ["--max-model-len=2048"]);
    // The underscore spelling is the same option to vLLM; the adapter's default comes first, so
    // the row's value is the last and wins, and the note says so.
    let plan = own(&["--max_model_len", "2048"], &[]);
    assert_eq!(ignored(&plan), [("-c", overridden_by("--max_model_len"))]);
    assert_eq!(
        tail(&plan),
        ["--max-model-len", "8192", "--max_model_len", "2048"]
    );
    // The row's value is the only one the knob readings credit.
    let readings = &plan.knobs().readings;
    assert_eq!(readings.len(), 1);
    assert_eq!(readings[0].value, "2048");
    // In the request, in either form.
    let plan = own(&[], &["--max-model-len", "512"]);
    assert_eq!(ignored(&plan), [("-c", overridden_by("--max-model-len"))]);
    let plan = own(&[], &["--max_model_len=512"]);
    assert_eq!(ignored(&plan), [("-c", overridden_by("--max_model_len"))]);
}

#[test]
fn the_notes_stay_on_the_plan_through_decoration_and_the_physical_stage() {
    let root = TempDir::new("vllm-precedence-stages");
    let config = with_preset(&root, "tp", &["--tensor-parallel-size", "2"]);
    let request = request("vllm-test", "tp", None, &[]);
    let primary = LaunchPlan::resolve(
        &config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Primary,
    )
    .unwrap();
    let decorated = primary.decorate(&DecorateCtx::default());
    let physical = decorated.physical(Port::from(9000));
    assert_eq!(primary.precedence().len(), 1);
    assert_eq!(decorated.precedence(), primary.precedence());
    assert_eq!(physical.precedence(), primary.precedence());
    assert_eq!(physical.knobs(), primary.knobs());
}

/// llama.cpp's adapter has drops of its own and says what it passes on (`llama_knobs`); the
/// engines that refuse what they cannot take, and NInfer and FreeToken, pass everything on whole.
#[test]
fn engines_with_no_drops_of_their_own_pass_every_source_on_whole() {
    let root = TempDir::new("vllm-precedence-others");
    let mut config = catalog(&root);
    config
        .presets
        .insert("extra".into(), strings(&["--anything", "1", "-c", "8"]));
    for key in ["ninfer-test", "freetoken-test"] {
        let request = request(key, "extra", None, &["--more"]);
        let model = config.resolve_model(key).unwrap();
        let engine = adapter(model.backend_kind());
        let build = EngineBuild::static_for(engine.spec());
        let input = ResolveInput {
            config: &config,
            model,
            request: &request,
            build: &build,
        };
        assert_eq!(engine.passed_on(&input), PassedOn::default(), "{key}");
    }
}
