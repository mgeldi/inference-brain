//! `LaunchPlan::from_built`: the plan of a command that was built earlier is the plan its request
//! resolved to, whatever the catalog has become since.

use super::*;
use crate::backend_kind::BackendKind;
use crate::config::parse_config;
use crate::launch::plan::PlanStage;
use crate::units::Port;

const CATALOG: &str = include_str!("../../../tests/fixtures/catalog.toml");

fn request(model: &str) -> LaunchRequest {
    LaunchRequest {
        model: model.to_string(),
        preset: "balanced".to_string(),
        port: None,
        extra_args: Vec::new(),
    }
}

#[test]
fn from_built_is_the_plan_resolve_made_for_every_fixture_model() {
    let config = parse_config(CATALOG).unwrap();
    let builds = EngineBuilds::static_only();
    for model in &config.models {
        let resolved =
            LaunchPlan::resolve(&config, &builds, &request(&model.key), LaunchRole::Primary)
                .unwrap();

        let restarted = LaunchPlan::from_built(
            &config,
            &builds,
            resolved.built().clone(),
            LaunchRole::Primary,
        );

        assert_eq!(restarted.built(), resolved.built(), "{}", model.key);
        assert_eq!(restarted.command(), resolved.command(), "{}", model.key);
        assert_eq!(restarted.facts(), resolved.facts(), "{}", model.key);
        assert_eq!(restarted.build(), resolved.build(), "{}", model.key);
        assert_eq!(restarted.stage(), PlanStage::Built, "{}", model.key);
        assert_eq!(restarted.role(), LaunchRole::Primary, "{}", model.key);
        assert!(
            std::ptr::eq(restarted.spec(), resolved.spec()),
            "{}",
            model.key
        );
    }
}

#[test]
fn a_command_whose_model_left_the_catalog_still_has_a_plan_without_a_slot_window() {
    let config = parse_config(CATALOG).unwrap();
    let builds = EngineBuilds::static_only();
    let resolved = LaunchPlan::resolve(
        &config,
        &builds,
        &request("llama-test"),
        LaunchRole::Primary,
    )
    .unwrap();
    let mut built = resolved.built().clone();
    built.model_key = "gone".into();
    built.args.extend(["--parallel".into(), "4".into()]);

    let plan = LaunchPlan::from_built(&config, &builds, built.clone(), LaunchRole::Primary);

    assert_eq!(plan.built(), &built);
    assert_eq!(plan.facts().slots.parallel_slots, Some(4));
    assert_eq!(
        plan.facts().slots.slot_context,
        None,
        "there is no context to divide"
    );
    assert_eq!(plan.build(), resolved.build(), "the static build");
}

fn plan_with_args(args: &[&str]) -> LaunchPlan {
    plan_of(BackendKind::Vllm, args)
}

fn plan_of(backend: BackendKind, args: &[&str]) -> LaunchPlan {
    let command = LaunchCommand {
        program: "/opt/engine/server".into(),
        args: args.iter().map(ToString::to_string).collect(),
        env: vec![],
        model_key: "gone".into(),
        port: Port::from(8081),
        backend,
        backend_label: "test".into(),
    };
    LaunchPlan::from_built(
        &parse_config(CATALOG).unwrap(),
        &EngineBuilds::static_only(),
        command,
        LaunchRole::Primary,
    )
}

#[test]
fn the_public_host_is_the_last_host_option_in_either_spelling_or_the_loopback() {
    for (args, host) in [
        (&[][..], "127.0.0.1"),
        (&["--host", "0.0.0.0"][..], "0.0.0.0"),
        (&["--host=0.0.0.0", "--host", "localhost"][..], "localhost"),
        (&["--host", "localhost", "--host=0.0.0.0"][..], "0.0.0.0"),
        // A trailing option with no value names nothing and does not undo the earlier one.
        (&["--host", "0.0.0.0", "--host"][..], "0.0.0.0"),
        (&["--hostname=example", "--port", "9000"][..], "127.0.0.1"),
    ] {
        let plan = plan_with_args(args);
        assert_eq!(plan.facts().listen.public_host, host, "{args:?}");
        assert_eq!(
            plan.facts().listen.public_port,
            Port::from(8081),
            "{args:?}"
        );
    }
}

/// F4: the port a launch is published on is the command's. A catalog row that wrote its own
/// `--port` keeps it in the arguments (and, without a gateway, in the engine), so the fact is the
/// published port and not a claim about the one that is bound.
#[test]
fn listen_names_the_published_port_not_a_port_the_row_wrote() {
    let mut config = parse_config(CATALOG).unwrap();
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == "llama-test")
        .unwrap();
    model.args.extend(["--port".into(), "7777".into()]);
    let request = LaunchRequest {
        port: Some(Port::from(18080)),
        ..request("llama-test")
    };

    let plan = LaunchPlan::resolve(
        &config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Primary,
    )
    .unwrap();

    assert!(
        plan.built()
            .args
            .windows(2)
            .any(|pair| pair == ["--port", "7777"])
    );
    assert_eq!(plan.built().port, Port::from(18080));
    assert_eq!(plan.facts().listen.public_port, Port::from(18080));
    // The physical stage then makes the gateway's port the only one the engine is given.
    let physical = plan.physical(Port::from(28080));
    assert!(!physical.command().args.iter().any(|arg| arg == "7777"));
    assert_eq!(physical.facts().listen.public_port, Port::from(18080));
}

#[test]
fn model_artifact_is_position_zero_for_ninfer_dash_m_for_llama_and_model_option_for_vllm() {
    for (backend, args, artifact) in [
        // NInfer takes its model as the first argument and has no model option.
        (
            BackendKind::NInfer,
            &["/models/a.ninfer", "--model", "other", "-m", "x"][..],
            Some("/models/a.ninfer"),
        ),
        (BackendKind::NInfer, &[][..], None),
        // llama.cpp: the last `-m` or `--model`, split or inline.
        (
            BackendKind::LlamaCpp,
            &["--alias", "a", "-m", "/models/a.gguf"][..],
            Some("/models/a.gguf"),
        ),
        (
            BackendKind::LlamaCpp,
            &["-m", "/models/a.gguf", "--model=/models/b.gguf"][..],
            Some("/models/b.gguf"),
        ),
        (
            BackendKind::LlamaCpp,
            &["a.ninfer", "--alias", "a"][..],
            None,
        ),
        // vLLM: `--model`, else the second argument (`vllm serve MODEL`).
        (
            BackendKind::Vllm,
            &["serve", "example/model", "--host", "127.0.0.1"][..],
            Some("example/model"),
        ),
        (
            BackendKind::Vllm,
            &["serve", "example/model", "--model", "other/model"][..],
            Some("other/model"),
        ),
        // An option with no value names nothing; the check that refuses it is the artifact check's.
        (BackendKind::LlamaCpp, &["--alias", "a", "-m"][..], None),
    ] {
        let plan = plan_of(backend, args);
        assert_eq!(
            plan.facts().model_artifact.as_deref(),
            artifact,
            "{} {args:?}",
            backend.as_str()
        );
    }
}

#[test]
fn every_fixture_model_names_its_artifact_in_its_plan() {
    let config = parse_config(CATALOG).unwrap();
    for model in &config.models {
        let plan = LaunchPlan::resolve(
            &config,
            &EngineBuilds::static_only(),
            &request(&model.key),
            LaunchRole::Primary,
        )
        .unwrap();
        assert!(plan.facts().model_artifact.is_some(), "{}", model.key);
    }
}
