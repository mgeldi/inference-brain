//! `LaunchPlan::decorate`: each decoration on its own, in order together, for the engines that
//! have it and the ones that do not, and the properties a restart relies on: decorating starts
//! from `built`, so decorating a decorated plan changes nothing, and only the roles that start
//! something are decorated.

use super::*;
use crate::backend_kind::BackendKind;
use crate::backend_kind::capabilities::TelemetryStrategy;
use crate::backend_kind::engine::{EngineBuild, EngineSpec, HostPolicy, ListenSpec};
use crate::backends::builds::EngineBuilds;
use crate::config::{Config, parse_config};
use crate::launch::plan::PlanStage;
use crate::units::Port;
use std::sync::Arc;

const CATALOG: &str = include_str!("../../../tests/fixtures/catalog.toml");

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

fn command(backend: BackendKind, args: &[&str]) -> LaunchCommand {
    LaunchCommand {
        program: "/opt/engine/server".into(),
        args: strings(args),
        env: vec![],
        model_key: "decorate-test".into(),
        port: Port::from(8081),
        backend,
        backend_label: "test".into(),
    }
}

fn config() -> Config {
    parse_config(CATALOG).unwrap()
}

/// A plan of `role` over `args`, for a model the catalog does not have.
fn plan(backend: BackendKind, role: LaunchRole, args: &[&str]) -> LaunchPlan {
    LaunchPlan::from_built(
        &config(),
        &EngineBuilds::static_only(),
        command(backend, args),
        role,
    )
}

fn primary(backend: BackendKind, args: &[&str]) -> LaunchPlan {
    plan(backend, LaunchRole::Primary, args)
}

fn edit(kind: EditKind, option: &str) -> AppliedEdit {
    AppliedEdit {
        kind,
        option: option.to_owned(),
    }
}

fn conversations(directory: &str) -> DecorateCtx {
    DecorateCtx {
        conversation_dir: Some(directory.into()),
        ..DecorateCtx::default()
    }
}

#[test]
fn s0_drops_the_staging_transport_in_both_spellings_and_says_so() {
    let built = primary(
        BackendKind::Strata,
        &[
            "--port",
            "8081",
            "--slot-save-stage-path",
            "/synthetic/stage/a",
            "--slot-save-stage-path=/synthetic/stage/b",
            "--kv",
            "int8",
        ],
    );

    let decorated = built.decorate(&DecorateCtx::default());

    assert_eq!(decorated.command().args, ["--port", "8081", "--kv", "int8"]);
    assert_eq!(
        decorated.edits(),
        [edit(EditKind::Removed, "--slot-save-stage-path")]
    );
    assert_eq!(
        built.command(),
        built.built(),
        "the plan it came from is untouched"
    );
}

#[test]
fn a_command_that_needs_nothing_comes_back_as_built_but_for_the_metrics_flag() {
    for backend in BackendKind::ALL {
        let built = primary(backend, &["--port", "8081", "-c", "4096"]);

        let decorated = built.decorate(&DecorateCtx::default());

        assert_eq!(decorated.stage(), PlanStage::Decorated);
        // llama.cpp is asked for its metrics endpoint whatever else the launch is; no other
        // engine is asked for anything.
        let metrics = backend.spec().launch.metrics_flag;
        let expected: Vec<_> = metrics
            .map(|flag| edit(EditKind::Added, flag))
            .into_iter()
            .collect();
        assert_eq!(decorated.edits(), expected, "{}", backend.as_str());
        let mut args = built.built().args.clone();
        args.extend(metrics.map(String::from));
        assert_eq!(decorated.command().args, args, "{}", backend.as_str());
    }
}

#[test]
fn s1_adds_the_slot_path_once_and_only_where_the_engine_has_a_slot_cache() {
    let ctx = conversations("/synthetic/cache");
    let llama = primary(BackendKind::LlamaCpp, &["-m", "model.gguf"]).decorate(&ctx);
    assert_eq!(
        llama.command().args,
        [
            "-m",
            "model.gguf",
            "--slot-save-path",
            "/synthetic/cache",
            "--metrics"
        ]
    );
    assert_eq!(llama.edits()[0], edit(EditKind::Added, "--slot-save-path"));

    // The command names a directory in either spelling: it is not told another.
    for named in [
        &["--slot-save-path", "/mine"][..],
        &["--slot-save-path=/mine"][..],
    ] {
        let own = primary(BackendKind::Strata, named).decorate(&ctx);
        assert_eq!(own.command().args, named);
        assert!(own.edits().is_empty());
    }

    // No other engine exports its conversations.
    for backend in [
        BackendKind::Vllm,
        BackendKind::NInfer,
        BackendKind::FreeToken,
        BackendKind::PolyStrata,
    ] {
        let other = primary(backend, &["--port", "8081"]).decorate(&ctx);
        assert_eq!(
            other.command().args,
            ["--port", "8081"],
            "{}",
            backend.as_str()
        );
    }
}

#[test]
fn s2_writes_metrics_last_and_once_and_for_a_primary_launch_only() {
    let built = ["--metrics", "-t", "4", "--metrics=all"];
    let primary = primary(BackendKind::LlamaCpp, &built).decorate(&DecorateCtx::default());
    assert_eq!(primary.command().args, ["-t", "4", "--metrics"]);
    assert_eq!(primary.edits(), [edit(EditKind::Replaced, "--metrics")]);

    // `ib launch` has no performance session to feed: it is not asked for the endpoint.
    let foreground = plan(BackendKind::LlamaCpp, LaunchRole::Foreground, &built)
        .decorate(&DecorateCtx::default());
    assert_eq!(foreground.command().args, built);
    assert!(foreground.edits().is_empty());
}

#[test]
fn s4_takes_out_the_options_the_engine_was_given_for_the_cache() {
    let ctx = DecorateCtx {
        strip_slot_cache: true,
        ..DecorateCtx::default()
    };
    let built = [
        "--port",
        "8081",
        "--expert-profile-save",
        "/synthetic/cache/profile",
        "--slot-save-path=/synthetic/cache",
        "--kv",
        "int8",
    ];

    let strata = primary(BackendKind::Strata, &built).decorate(&ctx);
    assert_eq!(strata.command().args, ["--port", "8081", "--kv", "int8"]);
    assert_eq!(
        strata.edits(),
        [
            edit(EditKind::Removed, "--slot-save-path"),
            edit(EditKind::Removed, "--expert-profile-save")
        ]
    );

    // An engine with no slot cache has nothing to take out.
    let vllm = primary(BackendKind::Vllm, &built).decorate(&ctx);
    assert_eq!(vllm.command().args, built);

    // The caller did not ask for it.
    let kept = primary(BackendKind::Strata, &built).decorate(&DecorateCtx::default());
    assert_eq!(kept.command().args, built);
}

#[test]
fn s5_adds_the_stage_path_only_where_the_engine_stages() {
    let ctx = DecorateCtx {
        stage_dir: Some("/synthetic/stage/launch-1".into()),
        ..DecorateCtx::default()
    };
    let strata = primary(BackendKind::Strata, &["--kv", "int8"]).decorate(&ctx);
    assert_eq!(
        strata.command().args,
        [
            "--kv",
            "int8",
            "--slot-save-stage-path",
            "/synthetic/stage/launch-1"
        ]
    );
    assert_eq!(
        strata.edits(),
        [edit(EditKind::Added, "--slot-save-stage-path")]
    );

    for backend in [
        BackendKind::LlamaCpp,
        BackendKind::PolyStrata,
        BackendKind::Vllm,
    ] {
        let other = primary(backend, &["--kv", "int8"]).decorate(&ctx);
        assert!(
            !other.command().args.iter().any(|arg| arg.contains("stage")),
            "{}",
            backend.as_str()
        );
    }
}

#[test]
fn the_decorations_leave_the_arguments_in_the_order_they_run_in() {
    let ctx = DecorateCtx {
        conversation_dir: Some("/synthetic/cache".into()),
        stage_dir: Some("/synthetic/stage/launch-2".into()),
        ..DecorateCtx::default()
    };
    // S0 runs first: the transport an earlier launch left in the command does not survive S5.
    let strata = primary(
        BackendKind::Strata,
        &[
            "--port",
            "8081",
            "--slot-save-stage-path",
            "/synthetic/stage/launch-1",
        ],
    )
    .decorate(&ctx);

    assert_eq!(
        strata.command().args,
        [
            "--port",
            "8081",
            "--slot-save-path",
            "/synthetic/cache",
            "--slot-save-stage-path",
            "/synthetic/stage/launch-2"
        ]
    );
    assert_eq!(
        strata.edits(),
        [
            edit(EditKind::Removed, "--slot-save-stage-path"),
            edit(EditKind::Added, "--slot-save-path"),
            edit(EditKind::Added, "--slot-save-stage-path"),
        ]
    );
}

#[test]
fn decorating_a_decorated_plan_equals_decorating_built() {
    let contexts = [
        DecorateCtx::default(),
        conversations("/synthetic/cache"),
        DecorateCtx {
            strip_slot_cache: true,
            ..conversations("/synthetic/cache")
        },
        DecorateCtx {
            stage_dir: Some("/synthetic/stage/launch-1".into()),
            ..DecorateCtx::default()
        },
    ];
    for backend in BackendKind::ALL {
        let built = primary(
            backend,
            &[
                "--port",
                "8081",
                "--metrics",
                "--slot-save-stage-path",
                "/old",
            ],
        );
        for ctx in &contexts {
            let once = built.decorate(ctx);
            let twice = once.decorate(ctx);
            assert_eq!(twice.command(), once.command(), "{}", backend.as_str());
            assert_eq!(twice.edits(), once.edits(), "{}", backend.as_str());
            assert_eq!(twice.built(), built.built(), "{}", backend.as_str());
            assert_eq!(twice.stage(), PlanStage::Decorated);
        }
    }
}

#[test]
fn decorating_with_another_ctx_replaces_the_earlier_decoration() {
    let built = primary(BackendKind::Strata, &["--port", "8081"]);
    let asked = built.decorate(&conversations("/synthetic/cache"));
    assert!(
        asked
            .command()
            .args
            .contains(&"--slot-save-path".to_owned())
    );

    let given_up = asked.decorate(&DecorateCtx::default());

    assert_eq!(given_up.command(), built.built());
    assert!(given_up.edits().is_empty());
}

/// A plan that describes a launch and starts nothing is not decorated. The same `matches!` keeps
/// the sidecar and the probe plans (Task 11) undecorated; their tests pin that where they build
/// them.
#[test]
fn a_preview_plan_is_not_decorated() {
    let ctx = DecorateCtx {
        conversation_dir: Some("/synthetic/cache".into()),
        strip_slot_cache: true,
        stage_dir: Some("/synthetic/stage/launch-1".into()),
    };
    let preview = plan(
        BackendKind::LlamaCpp,
        LaunchRole::Preview,
        &["--metrics", "--slot-save-stage-path", "/old"],
    );

    let decorated = preview.decorate(&ctx);

    assert_eq!(decorated.command(), preview.built());
    assert_eq!(decorated.stage(), PlanStage::Built);
    assert!(decorated.edits().is_empty());
}

/// The supervisor used to decide the decorations from the capability table; the plan decides
/// them from the spec. Where the two disagree, a backend would change what it is launched with.
#[test]
fn the_spec_and_the_capabilities_agree_on_which_engines_are_decorated() {
    for backend in BackendKind::ALL {
        let caps = backend.capabilities();
        let launch = backend.spec().launch;
        let name = backend.as_str();
        assert_eq!(
            launch.slot_cache.is_some(),
            caps.conversation_cache,
            "{name}: S1"
        );
        assert_eq!(
            launch.metrics_flag.is_some(),
            caps.telemetry == TelemetryStrategy::LlamaCppMetrics,
            "{name}: S2"
        );
        assert_eq!(
            launch
                .slot_cache
                .is_some_and(|cache| cache.stage_path.is_some()),
            caps.prompt_cache_writeback,
            "{name}: S5"
        );
    }
}

// The physical stage (S6).

const SPLIT_AND_INLINE: [&str; 9] = [
    "serve",
    "model",
    "--host=0.0.0.0",
    "--port=8081",
    "--host",
    "localhost",
    "--port",
    "8082",
    "--preserved",
];

#[test]
fn physical_replaces_split_and_inline_host_and_port() {
    for backend in BackendKind::ALL {
        let logical = primary(backend, &SPLIT_AND_INLINE);

        let physical = logical.physical(Port::from(18081));

        // Wherever the options stood, in either spelling: gone, and the engine's own at the end,
        // with every other argument where it was.
        assert_eq!(
            physical.command().args,
            [
                "serve",
                "model",
                "--preserved",
                "--host",
                "127.0.0.1",
                "--port",
                "18081"
            ],
            "{}",
            backend.as_str()
        );
        assert_eq!(physical.command().port, Port::from(18081));
        assert_eq!(physical.stage(), PlanStage::Physical);
        assert_eq!(physical.command().program, logical.command().program);
        assert_eq!(physical.command().env, logical.command().env);
        assert_eq!(
            physical.built(),
            logical.built(),
            "built keeps the public side"
        );
        assert_eq!(
            logical.command().port,
            Port::from(8081),
            "the logical plan is untouched"
        );
        assert_eq!(logical.stage(), PlanStage::Built);
    }
}

#[test]
fn physical_rewrites_the_decorated_command_and_keeps_its_decorations() {
    let decorated =
        primary(BackendKind::LlamaCpp, &SPLIT_AND_INLINE).decorate(&DecorateCtx::default());

    let physical = decorated.physical(Port::from(18081));

    assert_eq!(
        physical.command().args,
        [
            "serve",
            "model",
            "--preserved",
            "--metrics",
            "--host",
            "127.0.0.1",
            "--port",
            "18081"
        ]
    );
    assert_eq!(physical.edits(), decorated.edits());
}

#[test]
fn physical_is_idempotent() {
    for backend in BackendKind::ALL {
        let decorated = primary(backend, &SPLIT_AND_INLINE).decorate(&DecorateCtx::default());

        let once = decorated.physical(Port::from(18081));
        let twice = once.physical(Port::from(18081));

        assert_eq!(twice.command(), once.command(), "{}", backend.as_str());
        assert_eq!(twice.edits(), once.edits(), "{}", backend.as_str());
        assert_eq!(twice.stage(), PlanStage::Physical);
        // A different port replaces the port, nothing else.
        let moved = once.physical(Port::from(18082));
        assert_eq!(moved.command().args.len(), once.command().args.len());
        assert_eq!(moved.command().port, Port::from(18082));
        assert_eq!(
            moved.command().args.last().map(String::as_str),
            Some("18082")
        );
    }
}

#[test]
fn public_host_is_read_from_built_not_physical() {
    let logical = primary(
        BackendKind::LlamaCpp,
        &["--host", "0.0.0.0", "--port", "8081"],
    );
    let physical = logical
        .decorate(&DecorateCtx::default())
        .physical(Port::from(18081));

    // The plan keeps the public side after the rewrite...
    assert_eq!(physical.facts().listen.public_host, "0.0.0.0");
    assert_eq!(physical.facts().listen.public_port, Port::from(8081));
    assert_eq!(physical.facts(), logical.facts());
    // ... which the physical command no longer states: a host read from it would be the
    // engine's own, and the gateway would be told to listen on the loopback.
    let reread = LaunchPlan::from_built(
        &config(),
        &EngineBuilds::static_only(),
        physical.command().clone(),
        LaunchRole::Primary,
    );
    assert_eq!(reread.facts().listen.public_host, "127.0.0.1");
    assert_eq!(reread.facts().listen.public_port, Port::from(18081));
}

/// The flags are the spec's: an engine that spells its listen options differently is rewritten
/// by its own spelling and left alone in the other.
#[test]
fn listen_flags_come_from_the_spec() {
    let spec: &'static EngineSpec = Box::leak(Box::new(EngineSpec {
        listen: ListenSpec {
            host_flag: "--bind",
            port_flag: "--listen-port",
            host: HostPolicy::FromLaunch,
        },
        ..*BackendKind::Vllm.spec()
    }));
    let args = &[
        "--bind=0.0.0.0",
        "--host",
        "kept",
        "--listen-port",
        "8081",
        "--port",
        "kept-too",
    ];
    let base = primary(BackendKind::Vllm, args);
    let plan = LaunchPlan::at_built(
        spec,
        Arc::new(EngineBuild::static_for(spec)),
        LaunchRole::Primary,
        command(BackendKind::Vllm, args),
        base.facts().clone(),
    );

    let physical = plan.physical(Port::from(18081));

    assert_eq!(
        physical.command().args,
        [
            "--host",
            "kept",
            "--port",
            "kept-too",
            "--bind",
            "127.0.0.1",
            "--listen-port",
            "18081"
        ]
    );
}

#[test]
fn every_engine_listens_with_the_host_and_port_flags_the_gateway_rewrites() {
    for backend in BackendKind::ALL {
        let listen = backend.spec().listen;
        assert_eq!(
            (listen.host_flag, listen.port_flag),
            ("--host", "--port"),
            "{}",
            backend.as_str()
        );
    }
}

#[test]
fn has_option_reads_the_current_command_in_either_spelling() {
    let built = primary(
        BackendKind::Strata,
        &["--expert-profile-save", "/synthetic/profile", "--kv=int8"],
    );
    assert!(built.has_option("--expert-profile-save"));
    assert!(built.has_option("--kv"));
    assert!(!built.has_option("--spec"));

    // The command of the stage the plan is at, not the built one: what a decoration took out is
    // not an option of the launch.
    let stripped = built.decorate(&DecorateCtx {
        strip_slot_cache: true,
        ..DecorateCtx::default()
    });
    assert!(!stripped.has_option("--expert-profile-save"));
    assert!(
        stripped
            .built()
            .args
            .contains(&"--expert-profile-save".to_owned())
    );
}
