//! The NInfer telemetry hook: what a launch is given for its request log, and what it is given
//! back when the log cannot be had. The plan is the decorated plan of the catalog's NInfer model,
//! with the artifact on disk, as a start hands it to the hook.

use super::*;
use crate::backends::builds::EngineBuilds;
use crate::config::{Config, parse_config};
use crate::launch::argv::matches_option;
use crate::launch::plan::{AppliedEdit, DecorateCtx, EditKind, LaunchPlan, LaunchRole, PlanFacts};
use crate::launch::{LaunchCommand, LaunchRequest};
use crate::performance::{PerformanceSession, PerformanceSessionIdentity};
use crate::testkit::{TempDir, isolate_cache_dirs};
use crate::units::{Generation, Pid, Port};
use std::time::Instant;

const CATALOG: &str = include_str!("../../../../tests/fixtures/catalog.toml");
const LOG: &str = "--request-log-jsonl";
const INTERVAL: &str = "--log-stats-interval-ms";

fn config(temp: &TempDir) -> Config {
    let mut config = parse_config(CATALOG).unwrap();
    config.settings.model_dir = temp.join("models");
    isolate_cache_dirs(&mut config, temp);
    temp.write("models/test.ninfer", b"");
    config
}

fn request(extra: &[&str]) -> LaunchRequest {
    LaunchRequest {
        model: "ninfer-test".into(),
        preset: "balanced".into(),
        port: Some(Port::from(8081)),
        extra_args: extra.iter().map(ToString::to_string).collect(),
    }
}

/// The decorated primary plan of the NInfer model with `extra` request arguments.
fn plan(config: &Config, extra: &[&str]) -> LaunchPlan {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request(extra),
        LaunchRole::Primary,
    )
    .unwrap()
    .decorate(&DecorateCtx::default())
}

fn count(plan: &LaunchPlan, option: &str) -> usize {
    plan.command()
        .args
        .iter()
        .filter(|arg| matches_option(arg, option))
        .count()
}

fn value(plan: &LaunchPlan, option: &str) -> String {
    let args = &plan.command().args;
    let at = args.iter().position(|arg| arg == option).unwrap();
    args[at + 1].clone()
}

fn bound(prep: TelemetryPrep) -> PerformanceSession {
    prep.session.bind(PerformanceSessionIdentity {
        model: "ninfer-test".into(),
        pid: Pid::from(1),
        port: Port::from(8081),
        lifecycle_generation: Generation::from(1),
        started_at: Instant::now(),
    })
}

fn edit(kind: EditKind, option: &str) -> AppliedEdit {
    AppliedEdit {
        kind,
        option: option.into(),
    }
}

#[test]
fn ninfer_telemetry_prepares_the_log_and_appends_the_flags_once() {
    let temp = TempDir::new("ninfer-telemetry");
    let log_dir = temp.join("state");
    let host = SpawnHost {
        log_dir: Some(&log_dir),
    };
    let mut plan = plan(&config(&temp), &[]);

    let prep = prepare_telemetry(&mut plan, &host);

    let expected = log_dir.join("telemetry").join("ninfer-current.jsonl");
    assert_eq!(value(&plan, LOG), expected.display().to_string());
    assert_eq!(value(&plan, INTERVAL), "500");
    assert_eq!(plan.command().args[plan.command().args.len() - 4], LOG);
    assert_eq!((count(&plan, LOG), count(&plan, INTERVAL)), (1, 1));
    assert_eq!(
        plan.edits(),
        [edit(EditKind::Added, LOG), edit(EditKind::Added, INTERVAL)]
    );
    assert!(expected.is_file(), "the log is created");
    assert!(prep.warning.is_none() && prep.guard.is_some());
    assert_eq!(prep.added_options, [LOG, INTERVAL]);
}

/// Prepared again (what a restart's start does, from a plan that has it): still once each, on
/// every target, since the preparation reuses the log it finds.
#[test]
fn preparing_a_prepared_plan_again_keeps_each_flag_once() {
    let temp = TempDir::new("ninfer-telemetry");
    let log_dir = temp.join("state");
    let host = SpawnHost {
        log_dir: Some(&log_dir),
    };
    let mut plan = plan(&config(&temp), &[]);
    prepare_telemetry(&mut plan, &host);

    let again = prepare_telemetry(&mut plan, &host);

    assert_eq!((count(&plan, LOG), count(&plan, INTERVAL)), (1, 1));
    assert_eq!(again.added_options, [LOG], "the interval is already there");
}

#[test]
fn a_launch_keeps_its_own_interval_and_has_its_request_log_replaced() {
    let temp = TempDir::new("ninfer-telemetry");
    let config = config(&temp);
    let log_dir = temp.join("state");
    // The request may not name a log, so the stale ones are in the command, as a command that a
    // start decorated once carries them: in both spellings.
    let mut stale = plan(&config, &[INTERVAL, "250"]).command().clone();
    stale.args.extend([
        "--request-log-jsonl=/synthetic/old.jsonl".into(),
        LOG.into(),
        "/synthetic/older.jsonl".into(),
    ]);
    let mut plan = plan_of(&stale, &config);

    let prep = prepare_telemetry(
        &mut plan,
        &SpawnHost {
            log_dir: Some(&log_dir),
        },
    );

    assert_eq!(count(&plan, LOG), 1);
    assert_eq!(
        value(&plan, LOG),
        log_dir
            .join("telemetry")
            .join("ninfer-current.jsonl")
            .display()
            .to_string()
    );
    assert_eq!(
        (value(&plan, INTERVAL).as_str(), count(&plan, INTERVAL)),
        ("250", 1)
    );
    assert_eq!(
        prep.added_options,
        [LOG],
        "the launch keeps its own interval"
    );
    assert_eq!(
        plan.edits(),
        [edit(EditKind::Removed, LOG), edit(EditKind::Added, LOG)]
    );
}

fn plan_of(command: &LaunchCommand, config: &Config) -> LaunchPlan {
    LaunchPlan::from_built(
        config,
        &EngineBuilds::static_only(),
        command.clone(),
        LaunchRole::Primary,
    )
}

#[test]
fn a_launch_that_cannot_have_its_log_gets_neither_flag_and_a_session_that_says_why() {
    let temp = TempDir::new("ninfer-telemetry");
    let config = config(&temp);
    let log_dir = temp.join("state");
    let named = [LOG, "/synthetic/old.jsonl"];
    let mut cases: Vec<(&str, LaunchPlan, Option<&Path>, &str)> = Vec::new();
    // No log directory: the log the command names goes, and nothing replaces it.
    let mut with_stale = plan(&config, &[]);
    with_stale.append_option(LOG, named[1]);
    cases.push((
        "no log directory",
        with_stale,
        None,
        "telemetry_log_dir_unavailable",
    ));
    // The command names no model: there is nothing to keep the log from being.
    let artifactless = plan_of(&command_without_artifact(), &config);
    assert_eq!(artifactless.facts().model_artifact, None);
    cases.push((
        "no model artifact",
        artifactless,
        Some(&log_dir),
        "telemetry_setup_failed",
    ));
    // The model is not on disk (the one case that needs it gone: the rest do not get so far).
    let gone = plan(&config, &[]);
    std::fs::remove_file(temp.join("models/test.ninfer")).unwrap();
    cases.push((
        "model not on disk",
        gone,
        Some(&log_dir),
        "telemetry_setup_failed",
    ));

    for (label, mut plan, dir, code) in cases {
        let prep = prepare_telemetry(&mut plan, &SpawnHost { log_dir: dir });

        assert_eq!(
            (count(&plan, LOG), count(&plan, INTERVAL)),
            (0, 0),
            "{label}"
        );
        assert!(
            prep.guard.is_none() && prep.added_options.is_empty(),
            "{label}"
        );
        let warning = prep.warning.clone().expect(label);
        assert_eq!(warning.code(), code, "{label}");
        let session = bound(prep);
        assert_eq!(session.unavailable_error(), Some(&warning), "{label}");
    }
}

fn command_without_artifact() -> LaunchCommand {
    LaunchCommand {
        program: "/opt/engine/server".into(),
        args: Vec::new(),
        env: vec![],
        model_key: "ninfer-test".into(),
        port: Port::from(8081),
        backend: crate::backend_kind::BackendKind::NInfer,
        backend_label: "ninfer".into(),
    }
}

#[test]
fn the_error_texts_of_a_log_that_cannot_be_named_are_the_ones_the_supervisor_had() {
    assert_eq!(
        TelemetryError::NoArtifact.to_string(),
        "NInfer launch has no model artifact argument"
    );
    let collision = RequestLogError::DirectoryCollision {
        directory: "/telemetry".into(),
    };
    let text = collision.to_string();
    assert_eq!(TelemetryError::from(collision).to_string(), text);
}

/// What the launch has after a failed spawn-time check: neither the request log nor an interval
/// the preparation added, and a session that says the setup failed.
fn assert_taken_out_again(plan: &LaunchPlan, mut prep: TelemetryPrep, interval_kept: usize) {
    assert_eq!(count(plan, LOG), 0);
    assert_eq!(count(plan, INTERVAL), interval_kept);
    assert!(prep.guard.is_none() && prep.added_options.is_empty());
    let warning = prep.warning.take().expect("the failure is the warning");
    assert_eq!(warning.code(), "telemetry_setup_failed");
    assert_eq!(bound(prep).unavailable_error(), Some(&warning));
}

/// The two launches the spawn-time tests start from: one without a stats interval of its own, so
/// the preparation adds it, and one with, which keeps it (so one interval is left after a failure).
const SPAWN_CASES: [(&[&str], usize); 2] = [(&[], 0), (&[INTERVAL, "2000"], 1)];

/// A model artifact that is gone between preparing the log and the spawn leaves nothing the log
/// can be checked against: the launch loses both flags (the interval only if the preparation
/// added it). The check is made by both preparations, Unix and not, so this runs on every target.
#[test]
fn a_failed_preparation_removes_both_flags_and_marks_the_session_unavailable() {
    for (extra, interval_kept) in SPAWN_CASES {
        let temp = TempDir::new("ninfer-telemetry");
        let log_dir = temp.join("state");
        let mut plan = plan(&config(&temp), extra);
        let mut prep = prepare_telemetry(
            &mut plan,
            &SpawnHost {
                log_dir: Some(&log_dir),
            },
        );
        assert_eq!(count(&plan, LOG), 1);
        std::fs::remove_file(temp.join("models/test.ninfer")).unwrap();

        prep.ready_for_spawn(&mut plan);

        assert_taken_out_again(&plan, prep, interval_kept);
    }
}

/// A log directory replaced between preparing the log and the spawn is no longer the prepared
/// one either; only the Unix preparation holds the directory by identity.
#[cfg(unix)]
#[test]
fn a_log_directory_replaced_before_the_spawn_is_taken_out_of_the_launch() {
    for (extra, interval_kept) in SPAWN_CASES {
        let temp = TempDir::new("ninfer-telemetry");
        let log_dir = temp.join("state");
        let mut plan = plan(&config(&temp), extra);
        let mut prep = prepare_telemetry(
            &mut plan,
            &SpawnHost {
                log_dir: Some(&log_dir),
            },
        );
        assert_eq!(count(&plan, LOG), 1);
        let telemetry_dir = log_dir.join("telemetry");
        crate::platform::fs::replace(&telemetry_dir, &log_dir.join("moved-aside")).unwrap();
        std::fs::create_dir_all(&telemetry_dir).unwrap();

        prep.ready_for_spawn(&mut plan);

        assert_taken_out_again(&plan, prep, interval_kept);
    }
}

#[test]
fn a_log_that_is_still_what_was_prepared_leaves_the_launch_alone() {
    let temp = TempDir::new("ninfer-telemetry");
    let log_dir = temp.join("state");
    let mut plan = plan(&config(&temp), &[]);
    let mut prep = prepare_telemetry(
        &mut plan,
        &SpawnHost {
            log_dir: Some(&log_dir),
        },
    );
    let before = plan.command().clone();

    prep.ready_for_spawn(&mut plan);

    assert_eq!(plan.command(), &before);
    assert!(prep.guard.is_some() && prep.warning.is_none());
    assert!(bound(prep).unavailable_error().is_none());
}

/// The facts a hook reads are the plan's: the model artifact is the one the plan states.
#[test]
fn the_plan_facts_name_the_model_artifact_the_hook_prepares_the_log_for() {
    let temp = TempDir::new("ninfer-telemetry");
    let config = config(&temp);
    let plan = plan(&config, &[]);
    let PlanFacts { model_artifact, .. } = plan.facts().clone();
    assert_eq!(
        model_artifact.as_deref(),
        Some(
            config
                .settings
                .model_dir
                .join("test.ninfer")
                .display()
                .to_string()
                .as_str()
        )
    );
}

fn byte_pool_runtime(temp: &TempDir) -> Config {
    let mut config = config(temp);
    config.backends.get_mut("ninfer").unwrap().program = temp.write("runtime/bin/ninfer-serve", "");
    temp.write("runtime/lib/libninfer_ops.so", "");
    temp.write(
        "runtime/bin/ninfer-cli-schema.cpp",
        "\"--context-capacity\"",
    );
    config
}

#[test]
fn byte_pool_runtime_refuses_fork_options_before_launch() {
    let temp = TempDir::new("ninfer-fork-options");
    let config = byte_pool_runtime(&temp);
    for (flag, value) in [
        ("--vision-residency", "cpu"),
        ("--ngram-draft-tokens", "15"),
        ("--kv-headroom-mib", "512"),
        ("--vram-headroom-mib", "128"),
        ("--kv-dtype", "rk8v4"),
    ] {
        for args in [
            vec![flag.to_owned(), value.to_owned()],
            vec![format!("{flag}={value}")],
        ] {
            let request = LaunchRequest {
                extra_args: args,
                ..request(&[])
            };
            let error = LaunchPlan::resolve(
                &config,
                &EngineBuilds::static_only(),
                &request,
                LaunchRole::Primary,
            )
            .unwrap_err();
            assert!(error.to_string().contains(flag), "{error}");
        }
    }
}

#[test]
fn source_built_ninfer_uses_bytes_and_duration_without_changing_the_request_limit() {
    let temp = TempDir::new("ninfer-bytes");
    let config = byte_pool_runtime(&temp);
    let host = SpawnHost {
        log_dir: Some(temp.path()),
    };
    let mut default = plan(&config, &[]);
    assert_eq!(value(&default, "--context-capacity"), "auto");
    assert_eq!(count(&default, "--kv-capacity"), 0);
    prepare_telemetry(&mut default, &host);
    assert_eq!(value(&default, "--stats-interval"), "500ms");

    let args = [
        "--context-capacity",
        "8GiB",
        "--log-stats-interval-ms=250",
        "--default-max-tokens",
        "128",
        "--default-thinking-budget=32",
        "--lm-head-draft",
    ];
    let mut custom = plan(&config, &args);
    prepare_telemetry(&mut custom, &host);
    assert_eq!(count(&custom, "--context-capacity"), 1);
    assert_eq!(value(&custom, "--context-capacity"), "8GiB");
    assert_eq!(value(&custom, "--stats-interval"), "250ms");
    assert_eq!(value(&custom, "--max-tokens"), "128");
    assert_eq!(value(&custom, "--thinking-budget"), "32");
    assert_eq!(value(&custom, "--proposal-head"), "optimized");
    assert_eq!(custom.admission().pool, crate::launch::slots::Pool::Unknown);
    assert_eq!(custom.admission().request_ceiling, Some(4096));
    let refused = LaunchPlan::resolve(
        &config,
        &EngineBuilds::static_only(),
        &request(&["--kv-capacity", "8192"]),
        LaunchRole::Primary,
    )
    .unwrap_err();
    assert!(matches!(
        refused,
        crate::launch::LaunchError::NInferBytePool { .. }
    ));
}
