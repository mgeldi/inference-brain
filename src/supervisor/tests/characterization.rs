//! Characterization of the model lifecycle: the order of the lifecycle events and the `status`
//! projection after every step of switch and unload, the approval sidecar, a crash under
//! `stay_stopped`, a GPU lease, restart with set_mode, and shutdown; then the fallback recovery
//! policy, a crash of a model that was ready, a GPU lease revoked, abandoned by its holder or
//! never resumed, and an approval sidecar that exits. The expected values are what the supervisor
//! produced on the code before it was split into submodules and before its primary and approval
//! bookkeeping was merged; the refactors of the lifecycle code that follow must keep them, so a
//! change here is a change of behaviour, not of structure.
//!
//! `startup_marker` events are counted, not placed: the log watcher threads record them, and
//! where they fall between the lifecycle events of the next step is up to the scheduler.

use super::*;

/// A supervisor on the fake host, with every answer of that host faked.
///
/// `FakeHost::default` writes the **real** `/proc/<pid>/oom_score_adj` of the child the fixture
/// spawned, because the fixtures run real (fake-server) processes. A refusal is a recorded event
/// (`supervisor/start.rs`: "a refusal is an event, never a failed start"), and on a loaded gate
/// the write of a process that is on its way out is refused — so the event list these goldens
/// compare gained an `oom_score_adj_failed` entry at the moment the scheduler chose, and the
/// transcript of a lease test no longer equalled its expected lines. The subject of this module
/// is the order of the lifecycle events, not the host's `/proc`, so the fixture answers the
/// adjustment with success.
fn quiet_supervisor(config: Config) -> Supervisor {
    let supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.fake().on_oom_score_adj(|_, _| Ok(()));
    supervisor
}

fn request(model: &str) -> LaunchRequest {
    LaunchRequest {
        model: model.to_string(),
        preset: "balanced".to_string(),
        port: Some(Port::from(0)),
        extra_args: Vec::new(),
    }
}

fn parsed(json: &str) -> serde_json::Value {
    serde_json::from_str(json).expect("the supervisor produces valid JSON")
}

/// A JSON string as text, `-` for null.
fn text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => "-".to_string(),
        serde_json::Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The kinds of the recorded events, oldest first, without the `startup_marker` events:
/// the log watcher threads record those, and where they fall between the lifecycle
/// events of the next step is up to the scheduler. They are counted instead. The host's answer
/// about a systemd scope (`backend_scoped`) is not a lifecycle event either: it is told apart
/// in `backend_scope`, and the goldens here are the order of the lifecycle.
fn event_kinds(supervisor: &Supervisor) -> Vec<String> {
    parsed(&supervisor.events_json())["events"]
        .as_array()
        .expect("an event list")
        .iter()
        .map(|event| text(&event["kind"]))
        .filter(|kind| kind != "startup_marker" && kind != "backend_scoped")
        .collect()
}

fn startup_markers(supervisor: &Supervisor) -> usize {
    supervisor
        .events_json()
        .matches("\"startup_marker\"")
        .count()
}

/// How many launches have logged their `ready` marker; the marker event is recorded
/// by the log watcher just after the status turns ready, so it settles last.
fn ready_markers(supervisor: &Supervisor) -> usize {
    supervisor
        .events_json()
        .matches("startup_marker=ready")
        .count()
}

/// Waits until `markers` launches have reported ready, in the status and the log.
fn settle(supervisor: &mut Supervisor, markers: usize) {
    wait_until(&format!("{markers} ready launches"), PATIENCE, || {
        let status = parsed(&supervisor.status_json());
        let ready = |startup: &serde_json::Value| startup.is_null() || startup["state"] == "ready";
        ready(&status["startup"])
            && ready(&status["approval"]["startup"])
            && ready_markers(supervisor) >= markers
    });
}

/// `{state, model, preset, mode, port, backend, startup.state, approval.model and state,
/// lease.holders.len, recovery.action, last_event}` of `status_json()` (the mode from `runtime_json`,
/// which is where the status reports it) as one line.
fn projection(supervisor: &mut Supervisor) -> String {
    let status = parsed(&supervisor.status_json());
    let runtime = parsed(&supervisor.runtime_json("[]", None));
    format!(
        "state={} model={} preset={} mode={} port={} backend={} startup={} \
             approval={}/{} leases={} recovery={} last_event={}",
        text(&status["state"]),
        text(&status["model"]),
        text(&status["preset"]),
        text(&runtime["primary"]["mode"]),
        text(&status["port"]),
        text(&status["backend"]),
        text(&status["startup"]["state"]),
        text(&status["approval"]["model"]),
        text(&status["approval"]["state"]),
        status["lease"]["holders"].as_array().map_or(0, Vec::len),
        text(&status["recovery"]["action"]),
        text(&status["last_event"]),
    )
}

/// The transcript to compare: each step's projection, then the event kinds and the
/// number of startup markers.
fn transcript(steps: Vec<String>, supervisor: &Supervisor) -> Vec<String> {
    let mut lines = steps;
    lines.push(format!("events: {}", event_kinds(supervisor).join(" ")));
    lines.push(format!("startup markers: {}", startup_markers(supervisor)));
    lines
}

/// The launch arguments of every launch the fake server logged, the temporary
/// directory written as `<tmp>`.
fn launch_arguments(log: &Path, temp: &TempDir) -> Vec<String> {
    let root = temp.path().display().to_string();
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(|line| line.replace(&root, "<tmp>"))
        .collect()
}

#[test]
fn switch_a_to_b_then_unload() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = quiet_supervisor(config);
    let mut steps = vec![format!("new: {}", projection(&mut supervisor))];

    supervisor
        .switch(request("dense-test"), EventKind::Started)
        .unwrap();
    settle(&mut supervisor, 1);
    steps.push(format!("start a: {}", projection(&mut supervisor)));

    supervisor
        .switch(request("moe-test"), EventKind::Switched)
        .unwrap();
    settle(&mut supervisor, 2);
    steps.push(format!("switch b: {}", projection(&mut supervisor)));

    supervisor.unload_outcome().unwrap();
    steps.push(format!("unload: {}", projection(&mut supervisor)));

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "new: state=stopped model=- preset=- mode=- port=- backend=- startup=- approval=-/disabled leases=0 recovery=- last_event=initialized",
            "start a: state=running model=dense-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=-/disabled leases=0 recovery=- last_event=started",
            "switch b: state=running model=moe-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=-/disabled leases=0 recovery=- last_event=switched",
            "unload: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=-/disabled leases=0 recovery=- last_event=model_unloaded",
            "events: model_started model_stopped gpu_memory_release_unknown model_started model_stopped gpu_memory_release_unknown model_unloaded",
            "startup markers: 4",
        ]
    );
}

#[test]
fn approval_sidecar_starts_and_stops_with_the_primary() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.approval_model = Some("dense-test".to_string());
    let mut supervisor = quiet_supervisor(config);
    let mut steps = vec![format!("new: {}", projection(&mut supervisor))];

    supervisor.maintain_approval_sidecar("test");
    steps.push(format!(
        "sidecar without a primary: {}",
        projection(&mut supervisor)
    ));

    supervisor
        .switch(request("moe-test"), EventKind::Started)
        .unwrap();
    settle(&mut supervisor, 1);
    steps.push(format!("primary: {}", projection(&mut supervisor)));

    supervisor.maintain_approval_sidecar("test");
    settle(&mut supervisor, 2);
    steps.push(format!("sidecar: {}", projection(&mut supervisor)));
    let (primary, sidecar) = supervisor.current_pids();
    assert!(primary.is_some() && sidecar.is_some());

    supervisor.unload_outcome().unwrap();
    steps.push(format!("unload: {}", projection(&mut supervisor)));
    assert_eq!(supervisor.current_pids(), (None, None));
    assert_sidecar_identity_kept(&supervisor);

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "new: state=stopped model=- preset=- mode=- port=- backend=- startup=- approval=dense-test/stopped leases=0 recovery=- last_event=initialized",
            "sidecar without a primary: state=stopped model=- preset=- mode=- port=- backend=- startup=- approval=dense-test/stopped leases=0 recovery=- last_event=initialized",
            "primary: state=running model=moe-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=dense-test/stopped leases=0 recovery=- last_event=started",
            "sidecar: state=running model=moe-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=dense-test/running leases=0 recovery=- last_event=started",
            "unload: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=dense-test/stopped leases=0 recovery=- last_event=model_unloaded",
            "events: model_started approval_restarted model_stopped approval_stopped gpu_memory_release_unknown model_unloaded",
            "startup markers: 4",
        ]
    );
}

#[test]
fn crash_under_stay_stopped_records_one_exit_and_no_relaunch() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let script = format!(
        "#!/usr/bin/env bash\necho fake >> {}\nexit 42\n",
        log.display()
    );
    let config = config_with_fake_server(&temp, &script);
    assert_eq!(
        config.settings.recovery_on_unexpected_exit,
        RecoveryPolicy::StayStopped
    );
    let mut supervisor = quiet_supervisor(config);
    let mut steps = vec![format!("new: {}", projection(&mut supervisor))];

    supervisor
        .switch(request("dense-test"), EventKind::Started)
        .unwrap();
    wait_until("the recovery decision", PATIENCE, || {
        supervisor.recover_exited_model("test");
        supervisor.recovery.record().is_some()
    });
    steps.push(format!("crashed: {}", projection(&mut supervisor)));
    for _ in 0..3 {
        supervisor.recover_exited_model("test");
        supervisor.maintain_gpu_lease("test");
        supervisor.maintain_approval_sidecar("test");
    }
    steps.push(format!("later ticks: {}", projection(&mut supervisor)));
    steps.push(format!("launches: {}", launches(&log)));

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "new: state=stopped model=- preset=- mode=- port=- backend=- startup=- approval=-/disabled leases=0 recovery=- last_event=initialized",
            "crashed: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=-/disabled leases=0 recovery=stayed_stopped last_event=model_stayed_stopped_after_unexpected_exit",
            "later ticks: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=-/disabled leases=0 recovery=stayed_stopped last_event=model_stayed_stopped_after_unexpected_exit",
            "launches: 1",
            "events: model_started model_exited_unexpected model_stayed_stopped_after_unexpected_exit",
            "startup markers: 0",
        ]
    );
}

#[test]
fn gpu_lease_unloads_and_resumes_the_primary() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let config = config_with_fake_server(&temp, &ready_script(&log));
    let mut supervisor = quiet_supervisor(config);
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(2_000), Mib::from(20_000))));
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    let mut steps = vec![format!("new: {}", projection(&mut supervisor))];

    supervisor
        .switch(request("dense-test"), EventKind::Started)
        .unwrap();
    settle(&mut supervisor, 1);
    steps.push(format!("start: {}", projection(&mut supervisor)));

    let grant = supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    steps.push(format!(
        "lease (freed {}): {}",
        grant.freed_mib,
        projection(&mut supervisor)
    ));

    assert!(supervisor.release_gpu_lease(&grant.lease_id));
    steps.push(format!("released: {}", projection(&mut supervisor)));

    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    steps.push(format!("settling: {}", projection(&mut supervisor)));
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(11));
    settle(&mut supervisor, 2);
    steps.push(format!("resumed: {}", projection(&mut supervisor)));

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "new: state=stopped model=- preset=- mode=- port=- backend=- startup=- approval=-/disabled leases=0 recovery=- last_event=initialized",
            "start: state=running model=dense-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=-/disabled leases=0 recovery=- last_event=started",
            "lease (freed 20000): state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=-/disabled leases=1 recovery=- last_event=gpu_lease_acquired",
            "released: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=-/disabled leases=0 recovery=- last_event=gpu_lease_acquired",
            "settling: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=-/disabled leases=0 recovery=- last_event=gpu_lease_acquired",
            "resumed: state=running model=dense-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=-/disabled leases=0 recovery=- last_event=lease_resumed",
            "events: model_started model_stopped gpu_memory_released gpu_lease_acquired gpu_lease_released model_started lease_resumed",
            "startup markers: 4",
        ]
    );
}

#[test]
fn restart_and_set_mode_reuse_the_launch_state() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let config = config_with_fake_server(&temp, &ready_script(&log));
    let mut supervisor = quiet_supervisor(config);
    let mut steps = vec![format!("new: {}", projection(&mut supervisor))];

    supervisor
        .switch(request(FALLBACK_MODEL_KEY), EventKind::Started)
        .unwrap();
    settle(&mut supervisor, 1);
    steps.push(format!("start: {}", projection(&mut supervisor)));

    supervisor
        .set_mode(crate::testkit::mode_launch_from_body(r#"{"mode":"coding"}"#).unwrap())
        .unwrap();
    settle(&mut supervisor, 2);
    steps.push(format!("coding: {}", projection(&mut supervisor)));

    supervisor.restart_outcome().unwrap();
    settle(&mut supervisor, 3);
    steps.push(format!("restart: {}", projection(&mut supervisor)));
    let launched = launch_arguments(&log, &temp);
    assert_eq!(launched.len(), 3, "{launched:#?}");
    assert!(
        launched[1].contains("--presence-penalty 0.0"),
        "{}",
        launched[1]
    );
    assert_eq!(
        launched[2], launched[0],
        "a restart drops the mode arguments"
    );

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "new: state=stopped model=- preset=- mode=- port=- backend=- startup=- approval=-/disabled leases=0 recovery=- last_event=initialized",
            "start: state=running model=vision-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=-/disabled leases=0 recovery=- last_event=started",
            "coding: state=running model=vision-test preset=balanced mode=coding port=0 backend=llama-cpp startup=ready approval=-/disabled leases=0 recovery=- last_event=mode_changed",
            "restart: state=running model=vision-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=-/disabled leases=0 recovery=- last_event=restarted",
            "events: model_started model_stopped gpu_memory_release_unknown model_started model_stopped gpu_memory_release_unknown model_started",
            "startup markers: 6",
        ]
    );
}

#[test]
fn shutdown_stops_primary_and_sidecar() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.approval_model = Some("dense-test".to_string());
    let mut supervisor = quiet_supervisor(config);
    supervisor
        .switch(request("moe-test"), EventKind::Started)
        .unwrap();
    settle(&mut supervisor, 1);
    supervisor.maintain_approval_sidecar("test");
    settle(&mut supervisor, 2);
    let mut steps = vec![format!("running: {}", projection(&mut supervisor))];
    let (primary, sidecar) = supervisor.current_pids();
    let (primary, sidecar) = (primary.unwrap(), sidecar.unwrap());

    supervisor.shutdown();
    steps.push(format!("shutdown: {}", projection(&mut supervisor)));
    assert_eq!(supervisor.current_pids(), (None, None));
    assert_sidecar_identity_kept(&supervisor);
    assert!(!process_is_alive(primary.get()));
    assert!(!process_is_alive(sidecar.get()));

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "running: state=running model=moe-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=dense-test/running leases=0 recovery=- last_event=started",
            "shutdown: state=stopped model=moe-test preset=balanced mode=- port=0 backend=llama-cpp startup=cancelled approval=dense-test/stopped leases=0 recovery=- last_event=shutdown",
            "events: model_started approval_restarted model_stopped approval_stopped",
            "startup markers: 4",
        ]
    );
}

/// A fake server whose `doomed` model (a part of its file name) dies at once, before it has
/// logged a ready marker; every other model reports ready and stays up.
fn crash_at_start_script(log: &Path, doomed: &str) -> String {
    format!(
        "#!/usr/bin/env bash\n\
         echo fake \"$@\" >> {}\n\
         if [[ \"$*\" == *{doomed}* ]]; then\n\
           echo 'selected model died' >&2\n\
           exit 42\n\
         fi\n\
         echo 'main: starting the main loop...' >&2\n\
         echo 'srv  update_slots: all slots are idle' >&2\n\
         sleep 60\n",
        log.display()
    )
}

/// A fake server whose `doomed` model reports ready and then dies as soon as `trigger` exists;
/// every other model reports ready and stays up.
fn crash_when_ready_script(log: &Path, doomed: &str, trigger: &Path) -> String {
    format!(
        "#!/usr/bin/env bash\n\
         echo fake \"$@\" >> {}\n\
         echo 'main: starting the main loop...' >&2\n\
         echo 'srv  update_slots: all slots are idle' >&2\n\
         if [[ \"$*\" == *{doomed}* ]]; then\n\
           while [ ! -f {} ]; do sleep 0.05; done\n\
           echo 'selected model died' >&2\n\
           exit 42\n\
         fi\n\
         sleep 60\n",
        log.display(),
        trigger.display()
    )
}

/// What the status and the runtime view report about each server, as one line. These are the
/// fields a stop or an exit clears or keeps one by one, which the projection does not show:
/// the backend and public ports, the backend label, the startup state, and whether a launch
/// command is still held.
fn servers(supervisor: &mut Supervisor) -> String {
    let status = parsed(&supervisor.status_json());
    let runtime = parsed(&supervisor.runtime_json("[]", None));
    format!(
        "primary: state={} model={} port={} backend_port={} backend={} startup={} launch={} | \
             approval: state={} model={} port={} backend={} startup={} launch={}",
        text(&status["state"]),
        text(&status["model"]),
        text(&status["port"]),
        text(&status["backend_port"]),
        text(&status["backend"]),
        text(&status["startup"]["state"]),
        !runtime["primary"]["program"].is_null(),
        text(&status["approval"]["state"]),
        text(&status["approval"]["model"]),
        text(&status["approval"]["port"]),
        text(&status["approval"]["backend"]),
        text(&status["approval"]["startup"]["state"]),
        !runtime["approval"]["program"].is_null(),
    )
}

/// A stop or a reap of the sidecar keeps the model and the port it ran on: `servers()` cannot
/// show that, because the status falls back to the configured approval model and port, and the
/// testkit configures the very values the sidecar ran with.
fn assert_sidecar_identity_kept(supervisor: &Supervisor) {
    assert!(
        supervisor.approval.model.is_some(),
        "the stopped sidecar lost the model it ran"
    );
    assert!(
        supervisor.approval.backend_port.is_some(),
        "the stopped sidecar lost the port it ran on"
    );
}

/// The recovery decision of the status, as compact JSON (`null` when there is none).
fn recovery(supervisor: &mut Supervisor) -> String {
    parsed(&supervisor.status_json())["recovery"].to_string()
}

#[test]
fn fallback_policy_relaunches_the_fallback_after_a_crash_before_ready() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let last_model = temp.join("last-model");
    fs::write(&last_model, "dense-test\n").unwrap();
    let mut config = config_with_fake_server(&temp, &crash_at_start_script(&log, "dense.gguf"));
    config.settings.recovery_on_unexpected_exit = RecoveryPolicy::Fallback;
    let mut supervisor = Supervisor::with_terminal_output(config, Some(last_model.clone()), false);
    let mut steps = vec![format!("new: {}", projection(&mut supervisor))];

    supervisor
        .switch(request("dense-test"), EventKind::Started)
        .unwrap();
    wait_until("the fallback after the crash", PATIENCE, || {
        supervisor.recover_exited_model("test");
        supervisor.recovery.record().is_some()
    });
    settle(&mut supervisor, 1);
    steps.push(format!("fallback: {}", projection(&mut supervisor)));
    steps.push(format!("fallback: {}", servers(&mut supervisor)));
    steps.push(format!("recovery: {}", recovery(&mut supervisor)));
    steps.push(format!("last model file kept: {}", last_model.exists()));
    steps.push(format!("launches: {}", launches(&log)));

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "new: state=stopped model=- preset=- mode=- port=- backend=- startup=- approval=-/disabled leases=0 recovery=- last_event=initialized",
            "fallback: state=running model=vision-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=-/disabled leases=0 recovery=fallback last_event=fallback_started_after_unexpected_exit",
            "fallback: primary: state=running model=vision-test port=0 backend_port=0 backend=llama-cpp startup=ready launch=true | approval: state=disabled model=- port=- backend=- startup=- launch=false",
            "recovery: {\"failed_model\":\"dense-test\",\"cause\":\"unexpected_exit\",\"action\":\"fallback\",\"fallback_model\":\"vision-test\"}",
            "last model file kept: false",
            "launches: 2",
            "events: model_started model_exited_unexpected gpu_memory_release_unknown model_started fallback_started_after_unexpected_exit",
            "startup markers: 2",
        ]
    );
}

#[test]
fn a_ready_model_that_crashes_under_stay_stopped_takes_the_sidecar_with_it() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let trigger = temp.join("crash-now");
    let script = crash_when_ready_script(&log, "dense.gguf", &trigger);
    let mut config = config_with_fake_server(&temp, &script);
    config.settings.approval_model = Some("moe-test".to_string());
    assert_eq!(
        config.settings.recovery_on_unexpected_exit,
        RecoveryPolicy::StayStopped
    );
    let mut supervisor = quiet_supervisor(config);
    let mut steps = Vec::new();

    supervisor
        .switch(request("dense-test"), EventKind::Started)
        .unwrap();
    settle(&mut supervisor, 1);
    supervisor.maintain_approval_sidecar("test");
    settle(&mut supervisor, 2);
    steps.push(format!("ready: {}", projection(&mut supervisor)));
    steps.push(format!("ready: {}", servers(&mut supervisor)));

    fs::write(&trigger, "").unwrap();
    wait_until("the recovery decision", PATIENCE, || {
        supervisor.recover_exited_model("test");
        supervisor.recovery.record().is_some()
    });
    steps.push(format!("crashed: {}", projection(&mut supervisor)));
    steps.push(format!("crashed: {}", servers(&mut supervisor)));
    steps.push(format!("recovery: {}", recovery(&mut supervisor)));
    for _ in 0..3 {
        supervisor.recover_exited_model("test");
        supervisor.maintain_gpu_lease("test");
        supervisor.maintain_approval_sidecar("test");
    }
    steps.push(format!("later ticks: {}", projection(&mut supervisor)));
    steps.push(format!("later ticks: {}", servers(&mut supervisor)));
    steps.push(format!("launches: {}", launches(&log)));
    assert_eq!(supervisor.current_pids(), (None, None));
    assert_sidecar_identity_kept(&supervisor);

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "ready: state=running model=dense-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=moe-test/running leases=0 recovery=- last_event=started",
            "ready: primary: state=running model=dense-test port=0 backend_port=0 backend=llama-cpp startup=ready launch=true | approval: state=running model=moe-test port=0 backend=llama-cpp startup=ready launch=true",
            "crashed: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=moe-test/stopped leases=0 recovery=stayed_stopped last_event=model_stayed_stopped_after_unexpected_exit",
            "crashed: primary: state=stopped model=- port=- backend_port=- backend=- startup=cancelled launch=false | approval: state=stopped model=moe-test port=0 backend=llama-cpp startup=- launch=false",
            "recovery: {\"failed_model\":\"dense-test\",\"cause\":\"unexpected_exit\",\"action\":\"stayed_stopped\",\"fallback_model\":null}",
            "later ticks: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=moe-test/stopped leases=0 recovery=stayed_stopped last_event=model_stayed_stopped_after_unexpected_exit",
            "later ticks: primary: state=stopped model=- port=- backend_port=- backend=- startup=cancelled launch=false | approval: state=stopped model=moe-test port=0 backend=llama-cpp startup=- launch=false",
            "launches: 2",
            "events: model_started approval_restarted model_exited_unexpected approval_stopped model_stayed_stopped_after_unexpected_exit",
            "startup markers: 4",
        ]
    );
}

#[test]
fn a_ready_model_that_crashes_under_fallback_relaunches_the_fallback_next_to_the_sidecar() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let trigger = temp.join("crash-now");
    let script = crash_when_ready_script(&log, "dense.gguf", &trigger);
    let mut config = config_with_fake_server(&temp, &script);
    config.settings.approval_model = Some("moe-test".to_string());
    config.settings.recovery_on_unexpected_exit = RecoveryPolicy::Fallback;
    let mut supervisor = quiet_supervisor(config);
    let mut steps = Vec::new();

    supervisor
        .switch(request("dense-test"), EventKind::Started)
        .unwrap();
    settle(&mut supervisor, 1);
    supervisor.maintain_approval_sidecar("test");
    settle(&mut supervisor, 2);
    steps.push(format!("ready: {}", projection(&mut supervisor)));
    steps.push(format!("ready: {}", servers(&mut supervisor)));
    let sidecar = supervisor.current_pids().1.unwrap();

    fs::write(&trigger, "").unwrap();
    wait_until("the fallback after the crash", PATIENCE, || {
        supervisor.recover_exited_model("test");
        supervisor.recovery.record().is_some()
    });
    settle(&mut supervisor, 3);
    steps.push(format!("fallback: {}", projection(&mut supervisor)));
    steps.push(format!("fallback: {}", servers(&mut supervisor)));
    steps.push(format!("recovery: {}", recovery(&mut supervisor)));
    assert_eq!(supervisor.current_pids().1, Some(sidecar));
    for _ in 0..3 {
        supervisor.recover_exited_model("test");
        supervisor.maintain_approval_sidecar("test");
    }
    steps.push(format!("later ticks: {}", projection(&mut supervisor)));
    steps.push(format!("launches: {}", launches(&log)));

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "ready: state=running model=dense-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=moe-test/running leases=0 recovery=- last_event=started",
            "ready: primary: state=running model=dense-test port=0 backend_port=0 backend=llama-cpp startup=ready launch=true | approval: state=running model=moe-test port=0 backend=llama-cpp startup=ready launch=true",
            "fallback: state=running model=vision-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=moe-test/running leases=0 recovery=fallback last_event=fallback_started_after_unexpected_exit",
            "fallback: primary: state=running model=vision-test port=0 backend_port=0 backend=llama-cpp startup=ready launch=true | approval: state=running model=moe-test port=0 backend=llama-cpp startup=ready launch=true",
            "recovery: {\"failed_model\":\"dense-test\",\"cause\":\"unexpected_exit\",\"action\":\"fallback\",\"fallback_model\":\"vision-test\"}",
            "later ticks: state=running model=vision-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=moe-test/running leases=0 recovery=fallback last_event=fallback_started_after_unexpected_exit",
            "launches: 3",
            "events: model_started approval_restarted model_exited_unexpected gpu_memory_release_unknown model_started fallback_started_after_unexpected_exit",
            "startup markers: 6",
        ]
    );
}

#[test]
fn a_fallback_that_crashes_too_waits_out_the_recovery_backoff() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut config = config_with_fake_server(&temp, &crash_at_start_script(&log, ".gguf"));
    config.settings.recovery_on_unexpected_exit = RecoveryPolicy::Fallback;
    let mut supervisor = quiet_supervisor(config);
    let mut steps = Vec::new();
    let exits = |supervisor: &Supervisor| {
        event_kinds(supervisor)
            .iter()
            .filter(|kind| *kind == "model_exited_unexpected")
            .count()
    };

    supervisor
        .switch(request("dense-test"), EventKind::Started)
        .unwrap();
    wait_until("the fallback after the first crash", PATIENCE, || {
        supervisor.recover_exited_model("test");
        supervisor.recovery.record().is_some()
    });
    // No status read in between: it would reap the fallback's exit, and when it does is a race.
    wait_until("the second crash", PATIENCE, || {
        supervisor.recover_exited_model("test");
        exits(&supervisor) >= 2
    });
    steps.push(format!("backoff: {}", projection(&mut supervisor)));
    steps.push(format!("backoff: {}", servers(&mut supervisor)));
    steps.push(format!("recovery: {}", recovery(&mut supervisor)));
    for _ in 0..2 {
        supervisor.recover_exited_model("test");
    }
    steps.push(format!("later ticks: {}", projection(&mut supervisor)));
    steps.push(format!("launches: {}", launches(&log)));

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "backoff: state=stopped model=vision-test preset=balanced mode=- port=0 backend=llama-cpp startup=cancelled approval=-/disabled leases=0 recovery=fallback last_event=fallback_recovery_backoff",
            "backoff: primary: state=stopped model=vision-test port=0 backend_port=0 backend=llama-cpp startup=cancelled launch=false | approval: state=disabled model=- port=- backend=- startup=- launch=false",
            "recovery: {\"failed_model\":\"dense-test\",\"cause\":\"unexpected_exit\",\"action\":\"fallback\",\"fallback_model\":\"vision-test\"}",
            "later ticks: state=stopped model=vision-test preset=balanced mode=- port=0 backend=llama-cpp startup=cancelled approval=-/disabled leases=0 recovery=fallback last_event=fallback_recovery_backoff",
            "launches: 2",
            "events: model_started model_exited_unexpected gpu_memory_release_unknown model_started fallback_started_after_unexpected_exit model_exited_unexpected fallback_recovery_backoff fallback_recovery_backoff fallback_recovery_backoff",
            "startup markers: 0",
        ]
    );
}

#[test]
fn revoking_the_gpu_leases_reloads_the_primary_at_once() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let config = config_with_fake_server(&temp, &ready_script(&log));
    let mut supervisor = quiet_supervisor(config);
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(2_000), Mib::from(20_000))));
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    let mut steps = Vec::new();

    supervisor
        .switch(request("dense-test"), EventKind::Started)
        .unwrap();
    settle(&mut supervisor, 1);
    supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    steps.push(format!("lease: {}", projection(&mut supervisor)));
    steps.push(format!("lease: {}", servers(&mut supervisor)));

    supervisor.revoke_gpu_leases().unwrap();
    settle(&mut supervisor, 2);
    steps.push(format!("revoked: {}", projection(&mut supervisor)));
    steps.push(format!("revoked: {}", servers(&mut supervisor)));
    steps.push(format!(
        "resume pending: {}",
        !parsed(&supervisor.status_json())["lease"]["resume"].is_null()
    ));
    steps.push(format!("launches: {}", launches(&log)));

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "lease: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=-/disabled leases=1 recovery=- last_event=gpu_lease_acquired",
            "lease: primary: state=stopped model=- port=- backend_port=- backend=- startup=cancelled launch=false | approval: state=disabled model=- port=- backend=- startup=- launch=false",
            "revoked: state=running model=dense-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=-/disabled leases=0 recovery=- last_event=lease_resumed",
            "revoked: primary: state=running model=dense-test port=0 backend_port=0 backend=llama-cpp startup=ready launch=true | approval: state=disabled model=- port=- backend=- startup=- launch=false",
            "resume pending: false",
            "launches: 2",
            "events: model_started model_stopped gpu_memory_released gpu_lease_acquired gpu_lease_revoked model_started lease_resumed",
            "startup markers: 4",
        ]
    );
}

#[test]
fn a_lease_holder_that_is_gone_ends_its_lease_and_the_primary_reloads() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let config = config_with_fake_server(&temp, &ready_script(&log));
    let mut supervisor = quiet_supervisor(config);
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(2_000), Mib::from(20_000))));
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    let mut steps = Vec::new();

    supervisor
        .switch(request("dense-test"), EventKind::Started)
        .unwrap();
    settle(&mut supervisor, 1);
    supervisor
        .acquire_gpu_lease("render", Pid::from(424_242), None)
        .unwrap();
    steps.push(format!("lease: {}", projection(&mut supervisor)));
    supervisor.fake().on_holder_alive(|_, _| false);
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));

    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    steps.push(format!("holder gone: {}", projection(&mut supervisor)));
    steps.push(format!("holder gone: {}", servers(&mut supervisor)));
    steps.push(format!(
        "resume pending: {}",
        !parsed(&supervisor.status_json())["lease"]["resume"].is_null()
    ));
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(11));
    settle(&mut supervisor, 2);
    steps.push(format!("resumed: {}", projection(&mut supervisor)));
    steps.push(format!("resumed: {}", servers(&mut supervisor)));
    steps.push(format!("launches: {}", launches(&log)));

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "lease: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=-/disabled leases=1 recovery=- last_event=gpu_lease_acquired",
            "holder gone: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=-/disabled leases=0 recovery=- last_event=gpu_lease_acquired",
            "holder gone: primary: state=stopped model=- port=- backend_port=- backend=- startup=cancelled launch=false | approval: state=disabled model=- port=- backend=- startup=- launch=false",
            "resume pending: true",
            "resumed: state=running model=dense-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=-/disabled leases=0 recovery=- last_event=lease_resumed",
            "resumed: primary: state=running model=dense-test port=0 backend_port=0 backend=llama-cpp startup=ready launch=true | approval: state=disabled model=- port=- backend=- startup=- launch=false",
            "launches: 2",
            "events: model_started model_stopped gpu_memory_released gpu_lease_acquired lease_holder_gone model_started lease_resumed",
            "startup markers: 4",
        ]
    );
}

#[test]
fn a_lease_resume_that_gave_up_leaves_the_primary_stopped() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let config = config_with_fake_server(&temp, &ready_script(&log));
    let mut supervisor = quiet_supervisor(config);
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(2_000), Mib::from(20_000))));
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    let mut steps = Vec::new();

    supervisor
        .switch(request("dense-test"), EventKind::Started)
        .unwrap();
    settle(&mut supervisor, 1);
    let grant = supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    assert!(supervisor.release_gpu_lease(&grant.lease_id));
    steps.push(format!("released: {}", projection(&mut supervisor)));
    steps.push(format!(
        "resume pending: {}",
        !parsed(&supervisor.status_json())["lease"]["resume"].is_null()
    ));
    supervisor.fake().on_free_mib(|| Ok(Mib::from(10)));

    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    supervisor.maintain_gpu_lease_at(
        "test",
        t0 + crate::gpu_lease::RESUME_DEADLINE + Duration::from_secs(1),
    );
    steps.push(format!("gave up: {}", projection(&mut supervisor)));
    steps.push(format!("gave up: {}", servers(&mut supervisor)));
    steps.push(format!(
        "resume pending: {}",
        !parsed(&supervisor.status_json())["lease"]["resume"].is_null()
    ));
    steps.push(format!("launches: {}", launches(&log)));

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "released: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=-/disabled leases=0 recovery=- last_event=gpu_lease_acquired",
            "resume pending: true",
            "gave up: state=stopped model=- preset=- mode=- port=- backend=- startup=cancelled approval=-/disabled leases=0 recovery=- last_event=lease_resume_gave_up",
            "gave up: primary: state=stopped model=- port=- backend_port=- backend=- startup=cancelled launch=false | approval: state=disabled model=- port=- backend=- startup=- launch=false",
            "resume pending: false",
            "launches: 1",
            "events: model_started model_stopped gpu_memory_released gpu_lease_acquired gpu_lease_released lease_resume_gave_up",
            "startup markers: 2",
        ]
    );
}

#[test]
fn an_approval_sidecar_that_exits_is_reaped_and_not_restarted_within_the_backoff() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let trigger = temp.join("crash-now");
    let script = crash_when_ready_script(&log, "dense.gguf", &trigger);
    let mut config = config_with_fake_server(&temp, &script);
    config.settings.approval_model = Some("dense-test".to_string());
    let mut supervisor = quiet_supervisor(config);
    let mut steps = Vec::new();

    supervisor
        .switch(request("moe-test"), EventKind::Started)
        .unwrap();
    settle(&mut supervisor, 1);
    supervisor.maintain_approval_sidecar("test");
    settle(&mut supervisor, 2);
    steps.push(format!("sidecar: {}", projection(&mut supervisor)));
    steps.push(format!("sidecar: {}", servers(&mut supervisor)));
    let primary = supervisor.current_pids().0.unwrap();

    fs::write(&trigger, "").unwrap();
    wait_until("the sidecar to be reaped", PATIENCE, || {
        supervisor.maintain_approval_sidecar("test");
        supervisor.current_pids().1.is_none()
    });
    steps.push(format!("exited: {}", projection(&mut supervisor)));
    steps.push(format!("exited: {}", servers(&mut supervisor)));
    for _ in 0..3 {
        supervisor.maintain_approval_sidecar("test");
    }
    steps.push(format!("later ticks: {}", projection(&mut supervisor)));
    steps.push(format!("later ticks: {}", servers(&mut supervisor)));
    steps.push(format!("launches: {}", launches(&log)));
    assert_eq!(supervisor.current_pids(), (Some(primary), None));
    assert_sidecar_identity_kept(&supervisor);

    let observed = transcript(steps, &supervisor);
    assert_eq!(
        observed,
        [
            "sidecar: state=running model=moe-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=dense-test/running leases=0 recovery=- last_event=started",
            "sidecar: primary: state=running model=moe-test port=0 backend_port=0 backend=llama-cpp startup=ready launch=true | approval: state=running model=dense-test port=0 backend=llama-cpp startup=ready launch=true",
            "exited: state=running model=moe-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=dense-test/stopped leases=0 recovery=- last_event=started",
            "exited: primary: state=running model=moe-test port=0 backend_port=0 backend=llama-cpp startup=ready launch=true | approval: state=stopped model=dense-test port=0 backend=llama-cpp startup=- launch=false",
            "later ticks: state=running model=moe-test preset=balanced mode=- port=0 backend=llama-cpp startup=ready approval=dense-test/stopped leases=0 recovery=- last_event=started",
            "later ticks: primary: state=running model=moe-test port=0 backend_port=0 backend=llama-cpp startup=ready launch=true | approval: state=stopped model=dense-test port=0 backend=llama-cpp startup=- launch=false",
            "launches: 2",
            "events: model_started approval_restarted approval_exited_unexpected",
            "startup markers: 4",
        ]
    );
}
