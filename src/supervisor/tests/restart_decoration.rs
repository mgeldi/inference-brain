//! Restarts start from the command the first start was built as (Q3): the primary keeps that
//! command beside the one it launched, and a lease that ends, a probe that restores the model and
//! a wake from hibernation hand it to the start again, which decorates it as it did the first
//! time. A Strata launch with a staged writeback shows it: the decorated command carries the
//! stage directory of its launch, and a restart that started from it would carry two.
//!
//! The Strata checkout is the qualification seam's (`prompt_cache::trust_runtime`); the program
//! is a script that records the arguments it was started with.

use super::*;
use crate::backends::strata::install_test_runtime;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::prompt_cache::{trust_runtime, trust_stage_filesystems};
use crate::testkit::backend::{isolate_cache_dirs, write_fake_server};

const CATALOG: &str = include_str!("../../../tests/fixtures/catalog.toml");
const STAGE_OPTION: &str = "--slot-save-stage-path";

/// The launch of the catalog's one model on a port nothing listens on (Strata refuses port 0).
fn request() -> LaunchRequest {
    LaunchRequest {
        model: "llama-test".to_string(),
        preset: "balanced".to_string(),
        port: Some(Port::from(unused_loopback_port())),
        extra_args: Vec::new(),
    }
}

/// A server that writes its arguments (NUL-terminated) to `launch-<n>` in `argv_dir`, then waits.
fn recording_script(argv_dir: &Path) -> String {
    format!(
        "#!/usr/bin/env bash\n\
         d={}\n\
         n=$(ls \"$d\" | grep -c '^launch-')\n\
         printf '%s\\0' \"$@\" > \"$d/tmp-$n\" && mv \"$d/tmp-$n\" \"$d/launch-$n\"\n\
         exec sleep 60\n",
        argv_dir.display()
    )
}

/// The catalog's llama.cpp model launched through the Strata adapter by the recording script, on
/// a checkout and a stage root the seam vouches for, with writeback asked for.
fn staged_strata(temp: &TempDir) -> Config {
    let mut config = parse_config(CATALOG).unwrap();
    config.settings.model_dir = temp.join("models");
    isolate_cache_dirs(&mut config, temp);
    let argv_dir = temp.join("argv");
    fs::create_dir_all(&argv_dir).unwrap();
    let program = temp.join("fake-strata");
    write_fake_server(&program, &recording_script(&argv_dir));
    config.backends.get_mut("llama-cpp").unwrap().program = program;
    install_test_runtime(&mut config, "llama-test", &temp.join("runtime"));
    config.settings.prompt_cache_writeback = true;
    config.settings.prompt_cache_max_entries = 1;
    config.settings.prompt_cache_stage_dir = temp.join("stage");
    trust_runtime(&temp.join("runtime"), "0.1.44");
    trust_stage_filesystems(&temp.join("stage"));
    config
}

/// The arguments launch number `n` was started with, once it has recorded them.
fn launched(temp: &TempDir, n: usize) -> Vec<String> {
    let path = temp.join(format!("argv/launch-{n}"));
    wait_until(
        &format!("launch {n} to record its arguments"),
        PATIENCE,
        || path.exists(),
    );
    let raw = fs::read(&path).unwrap();
    raw.split(|byte| *byte == 0)
        .filter(|argument| !argument.is_empty())
        .map(|argument| String::from_utf8(argument.to_vec()).unwrap())
        .collect()
}

/// `args` with the stage directory split off: the arguments before the stage option, and the
/// directory it names. The option is there exactly once, at the end.
fn without_stage_path(args: &[String]) -> (&[String], &Path) {
    let at = args.len() - 2;
    assert_eq!(args[at], STAGE_OPTION, "the stage option is last: {args:?}");
    assert_eq!(
        args.iter().filter(|arg| *arg == STAGE_OPTION).count(),
        1,
        "{args:?}"
    );
    (&args[..at], Path::new(&args[at + 1]))
}

/// A supervisor on the staged Strata catalog, started once. Returns it with the command that
/// start was built as and the arguments the first launch recorded.
fn started(temp: &TempDir) -> (Supervisor, LaunchCommand, Vec<String>) {
    let config = staged_strata(temp);
    let request = request();
    let built = build_command(&config, &request).unwrap();
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(2_000), Mib::from(20_000))));
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    supervisor.switch(request, EventKind::Started).unwrap();
    let first = launched(temp, 0);
    (supervisor, built, first)
}

/// What every restart must show: the restarted launch got the arguments of the first start, with
/// a stage directory of its own, and the command a further restart starts from is still the one
/// the model was built as.
fn assert_restarted_like_the_first_start(
    temp: &TempDir,
    supervisor: &Supervisor,
    built: &LaunchCommand,
    first: &[String],
) {
    let second = launched(temp, 1);
    let ((before, first_stage), (after, second_stage)) =
        (without_stage_path(first), without_stage_path(&second));
    assert_eq!(
        before, built.args,
        "the first start added only the stage path"
    );
    assert_eq!(after, before, "the restart added only the stage path too");
    assert_ne!(
        first_stage, second_stage,
        "each launch stages in its own directory"
    );
    for stage in [first_stage, second_stage] {
        assert_eq!(stage.parent(), Some(temp.join("stage").as_path()));
    }
    assert_eq!(supervisor.primary.built(), Some(built));
    let launch = supervisor.primary.launch.as_ref().unwrap();
    assert_eq!(count_launch_option(&launch.args, STAGE_OPTION), 1);
}

#[test]
fn lease_resume_restarts_from_the_built_command() {
    let temp = TempDir::new("restart-decoration");
    let (mut supervisor, built, first) = started(&temp);
    assert_eq!(supervisor.primary.built(), Some(&built));
    assert_ne!(
        supervisor.primary.launch.as_ref(),
        Some(&built),
        "the launch is decorated"
    );

    supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    supervisor.revoke_gpu_leases().unwrap();

    assert_restarted_like_the_first_start(&temp, &supervisor, &built, &first);
    assert!(supervisor.events_json().contains("lease_resumed"));
}

#[test]
fn a_probe_restore_restarts_from_the_built_command() {
    let temp = TempDir::new("restart-decoration");
    let (mut supervisor, built, first) = started(&temp);

    let lease = supervisor.acquire_context_probe_lease().unwrap();
    supervisor.stop_primary_for_probe(&lease).unwrap();
    supervisor.restore_primary_after_probe(&lease).unwrap();

    assert_restarted_like_the_first_start(&temp, &supervisor, &built, &first);
}

#[test]
fn a_wake_restarts_from_the_built_command_the_hibernation_remembered() {
    let temp = TempDir::new("restart-decoration");
    let (mut supervisor, built, first) = started(&temp);
    let target = supervisor.sleep.target().unwrap();
    assert_eq!(target.command, built, "the target is the built command");

    supervisor.stop_primary_and_approval().unwrap();
    supervisor.sleep.return_to_sleep_for_test();
    supervisor.wake_hibernated(target).unwrap();

    assert_restarted_like_the_first_start(&temp, &supervisor, &built, &first);
}

/// The `Primary` plan of `command` in the catalog of `supervisor`.
fn primary_plan(supervisor: &Supervisor, command: &LaunchCommand) -> LaunchPlan {
    LaunchPlan::from_built(
        &supervisor.config,
        &supervisor.builds,
        command.clone(),
        LaunchRole::Primary,
    )
}

#[test]
fn prompt_cache_prepare_no_longer_edits_the_command() {
    let temp = TempDir::new("restart-decoration");
    let config = staged_strata(&temp);
    let command = build_command(&config, &request()).unwrap();
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    let before = command.clone();
    let plan = primary_plan(&supervisor, &command);

    // A checkout that qualifies: the stage directory comes back as a decision, and the command is
    // as it was.
    let prepared = supervisor
        .prepare_prompt_cache(&plan, false, Port::from(0))
        .unwrap();

    assert_eq!(command, before);
    let stage = prepared.stage_dir.expect("the launch stages its writeback");
    assert_eq!(stage.parent(), Some(temp.join("stage").as_path()));
    assert!(!prepared.strip_slot_cache);
    assert!(prepared.launch.as_ref().unwrap().stages_writeback());
}

#[test]
fn an_unusable_cache_directory_is_a_decision_and_leaves_the_command_alone() {
    let temp = TempDir::new("restart-decoration");
    let mut config = staged_strata(&temp);
    let blocker = temp.write("blocker", b"a file, not a directory");
    config.settings.prompt_cache_dir = blocker.join("cache");
    let command = build_command(&config, &request()).unwrap();
    assert_eq!(count_launch_option(&command.args, "--slot-save-path"), 1);
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    let before = command.clone();
    let plan = primary_plan(&supervisor, &command);

    let prepared = supervisor
        .prepare_prompt_cache(&plan, false, Port::from(0))
        .unwrap();

    assert_eq!(command, before, "the slot path is still in the command");
    assert!(prepared.strip_slot_cache, "the decoration takes it out");
    assert_eq!(
        prepared.stage_dir, None,
        "a cache that failed stages nothing"
    );
    assert!(
        supervisor
            .events_json()
            .contains("prompt_cache_unavailable")
    );
}

/// NInfer's request log is telemetry the launch is given (S3, the adapter's hook). The built
/// command has none; every start prepares a fresh log and names it once, with the interval.
#[test]
fn a_restart_prepares_a_fresh_log_from_built() {
    let temp = TempDir::new("restart-decoration");
    let log_dir = temp.join("state");
    let request_log = log_dir.join("telemetry/ninfer-current.jsonl");
    let config = test_config_with_fake_ninfer(&temp);
    let ninfer = LaunchRequest {
        model: "ninfer-test".to_string(),
        preset: "balanced".to_string(),
        port: Some(Port::from(unused_loopback_port())),
        extra_args: Vec::new(),
    };
    let built = build_command(&config, &ninfer).unwrap();
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(log_dir));
    supervisor.switch(ninfer, EventKind::Switched).unwrap();
    let first = supervisor.primary.launch.clone().unwrap();
    assert_eq!(supervisor.primary.built(), Some(&built));
    assert_eq!(count_launch_option(&built.args, "--request-log-jsonl"), 0);
    assert_eq!(count_launch_option(&first.args, "--request-log-jsonl"), 1);
    assert_eq!(
        count_launch_option(&first.args, "--log-stats-interval-ms"),
        1
    );
    fs::write(&request_log, "records of the first launch\n").unwrap();

    let lease = supervisor.acquire_context_probe_lease().unwrap();
    supervisor.stop_primary_for_probe(&lease).unwrap();
    supervisor.restore_primary_after_probe(&lease).unwrap();

    let restarted = supervisor.primary.launch.clone().unwrap();
    assert_eq!(
        restarted.args, first.args,
        "the same decoration as the first start"
    );
    assert_eq!(fs::read(&request_log).unwrap(), b"", "a fresh log");
    assert_eq!(
        supervisor.primary.built(),
        Some(&built),
        "built still has no log"
    );
}

/// A llama.cpp primary behind the gateway with hibernation on, so that its launch carries the
/// conversation slot path (S1) and the metrics flag (S2): each is there once after a lease
/// resume, and the restart's argv is the first start's.
#[test]
fn a_llama_cpp_restart_decorates_once_like_the_first_start() {
    let temp = TempDir::new("restart-decoration");
    // The conversation archive refuses tmpfs, so it lives on disk, under the build directory.
    let disk = TempDir::new_in(&target_dir(), "restart-decoration");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.default_port =
        Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.prompt_cache_dir = disk.path().to_path_buf();
    config.settings.prompt_cache_writeback = false;
    // One slot: a launch without `-np` runs four and exports no conversation (WIN-218).
    for model in &mut config.models {
        if model.key == FALLBACK_MODEL_KEY {
            model.args.extend(["--parallel".into(), "1".into()]);
        }
    }
    let policy = crate::hibernation_policy::HibernationPolicy {
        enabled: true,
        idle_minutes: 1,
        max_cache_bytes: 1024 * 1024,
        ..Default::default()
    };
    let mut supervisor = Supervisor::new(config, None);
    supervisor.lease.set_blind_wait_for_test(Duration::ZERO);
    supervisor.fake().on_release_sample(|_| None);
    supervisor.fake().on_free_mib(|| Ok(Mib::from(u64::MAX)));
    let owner = Arc::new(Mutex::new(supervisor));
    let admission = owner.lock_recover().sleep.admission();
    let events = owner.lock_recover().event_log();
    let gateway = crate::inference_gateway::GatewayPorts::new(&owner, events, admission).unwrap();
    owner
        .lock_recover()
        .configure_gateway(gateway, &policy, temp.join("preferences.json"))
        .unwrap();
    let mut supervisor = owner.lock_recover();
    supervisor.start_fallback().unwrap();
    let first = supervisor.primary.launch.clone().unwrap();
    let built = supervisor.primary.built().cloned().unwrap();
    for option in ["--slot-save-path", "--metrics"] {
        assert_eq!(
            count_launch_option(&built.args, option),
            0,
            "{option}: built"
        );
        assert_eq!(
            count_launch_option(&first.args, option),
            1,
            "{option}: first start"
        );
    }

    supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    supervisor.revoke_gpu_leases().unwrap();

    let restarted = supervisor.primary.launch.clone().unwrap();
    assert_eq!(
        restarted.args, first.args,
        "the same decoration as the first start"
    );
    assert_eq!(supervisor.primary.built(), Some(&built));
    supervisor.shutdown();
}

/// Whatever ends a launch takes its plan with it: a stop, and a process that exits by itself.
#[test]
fn a_stopped_or_exited_primary_leaves_no_plan_behind() {
    let temp = TempDir::new("restart-decoration");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);
    supervisor.start_fallback().unwrap();
    assert!(supervisor.primary.launched().is_some() && supervisor.primary.launch.is_some());
    supervisor.stop_child().unwrap();
    assert!(supervisor.primary.launched().is_none() && supervisor.primary.launch.is_none());
    assert!(supervisor.current_primary_launch_state().is_none());

    let exiting = TempDir::new("restart-decoration");
    let script = "#!/usr/bin/env bash\nexit 42\n";
    let mut supervisor = Supervisor::new(config_with_fake_server(&exiting, script), None);
    supervisor.start_fallback().unwrap();
    wait_until("the exited model to be reaped", PATIENCE, || {
        supervisor.recover_exited_model("test");
        supervisor.primary.child.is_none()
    });
    assert!(supervisor.primary.launched().is_none() && supervisor.primary.launch.is_none());
    assert!(supervisor.current_primary_launch_state().is_none());
}
