//! When a switch reads the credentials of the model it starts, relative to the stop of the model
//! that serves. `@credential:` values are read before the old model stops, so a credential that
//! cannot be read refuses the switch and the old model keeps serving, on `/switch`, `/mode`,
//! `/restart` and `/fallback`; `/stop` stops on purpose and reads at the spawn; a start with
//! nothing to stop reads at the spawn when it has nothing kept (the fallback after a failed
//! spawn), and a restart of the model that was running reuses the secrets of its launch, so a
//! lease that resumes reads nothing.
//!
//! The keyring is a fake `secret-tool` the test installs for its own thread, which the supervisor
//! runs in place of the real program, or a source the test hands the supervisor
//! (`StandInSource`), so the real keyring is never reached. The backends are bash scripts that log
//! which model they were given and whether they got the secret, never the value.
//! [`catalog_that_crashes_on_a_rotation`] logs which of two secrets it was given, which is how a
//! test tells a launch that read the store again from one that reused the secret of a launch that
//! died.

use super::*;
use crate::testkit::credentials::{FakeSecretTool, StandInSource};

pub(super) const SECRET: &str = "fake-secret-value";

/// The model that serves before the switch.
pub(super) const SERVING: &str = "dense-test";
/// The model that is switched to, and whose `HF_TOKEN` is a `@credential:` marker.
pub(super) const CREDENTIALED: &str = "moe-test";
/// The fallback model of the catalog.
pub(super) const FALLBACK: &str = FALLBACK_MODEL_KEY;

pub(super) fn request(model: &str) -> LaunchRequest {
    LaunchRequest {
        model: model.to_string(),
        preset: "balanced".to_string(),
        port: Some(Port::from(0)),
        extra_args: Vec::new(),
    }
}

/// A supervisor on the three models of this file (`SERVING`, `CREDENTIALED` with
/// `HF_TOKEN=@credential:hf-token`, `FALLBACK`). Every launch appends one line to `log`:
/// `fake <resolved|none> <launch arguments>`, where the second word says whether the backend's
/// `HF_TOKEN` was the secret or was not set.
fn supervisor(temp: &TempDir, log: &Path) -> Supervisor {
    supervisor_with_credentials_on(temp, log, &[CREDENTIALED])
}

/// [`supervisor`], with `HF_TOKEN=@credential:hf-token` on each of `models` instead.
fn supervisor_with_credentials_on(temp: &TempDir, log: &Path, models: &[&str]) -> Supervisor {
    Supervisor::with_terminal_output(catalog(temp, log, models), None, false)
}

/// The catalog of [`supervisor_with_credentials_on`].
pub(super) fn catalog(temp: &TempDir, log: &Path, models: &[&str]) -> Config {
    credentialed(temp, &backend_script(log, "sleep 60\n"), models)
}

/// [`catalog`] on a backend that reports ready and then exits as soon as `trigger` exists: the
/// crash of a model that had become ready, for the recovery paths.
pub(super) fn catalog_that_crashes(
    temp: &TempDir,
    log: &Path,
    trigger: &Path,
    models: &[&str],
) -> Config {
    let crashes = format!(
        "while [ ! -f '{trigger}' ]; do sleep 0.05; done\nexit 42\n",
        trigger = trigger.display()
    );
    credentialed(temp, &backend_script(log, &crashes), models)
}

/// The backend script of [`catalog`]: the `resolved`/`none` line for the launch, the two ready
/// markers, and `tail` after them.
fn backend_script(log: &Path, tail: &str) -> String {
    format!(
        "#!/usr/bin/env bash\nif [ \"$HF_TOKEN\" = '{SECRET}' ]; then seen=resolved; else seen=none; fi\necho fake \"$seen\" \"$@\" >> '{log}'\necho 'main: starting the main loop...' >&2\necho 'srv  update_slots: all slots are idle' >&2\n{tail}",
        log = log.display()
    )
}

/// The value a rotation puts in the store, for [`catalog_that_crashes_on_a_rotation`].
pub(super) const ROTATED: &str = "rotated-secret-value";

/// [`catalog_that_crashes`] on a backend that names *which* secret it was given, never a value:
/// `stale` for [`SECRET`] (the one the model started with), `fresh` for [`ROTATED`] (the one a
/// rotation put in the store) and `none` for anything else. The word is what tells a launch that
/// read the store again from one that reused the secret of a launch that died.
pub(super) fn catalog_that_crashes_on_a_rotation(
    temp: &TempDir,
    log: &Path,
    trigger: &Path,
    models: &[&str],
) -> Config {
    let crashes = format!(
        "while [ ! -f '{trigger}' ]; do sleep 0.05; done\nexit 42\n",
        trigger = trigger.display()
    );
    let script = format!(
        "#!/usr/bin/env bash\nif [ \"$HF_TOKEN\" = '{ROTATED}' ]; then seen=fresh; elif [ \"$HF_TOKEN\" = '{SECRET}' ]; then seen=stale; else seen=none; fi\necho fake \"$seen\" \"$@\" >> '{log}'\necho 'main: starting the main loop...' >&2\necho 'srv  update_slots: all slots are idle' >&2\n{crashes}",
        log = log.display()
    );
    credentialed(temp, &script, models)
}

/// The testkit catalog on `script`, with `HF_TOKEN=@credential:hf-token` on each of `models`.
fn credentialed(temp: &TempDir, script: &str, models: &[&str]) -> Config {
    let mut config = config_with_fake_server(temp, script);
    for model in config
        .models
        .iter_mut()
        .filter(|model| models.contains(&model.key.as_str()))
    {
        model.env = vec![("HF_TOKEN".into(), "@credential:hf-token".into())];
    }
    config
}

/// The recorded events, oldest first, as `(kind, model)`, without `startup_marker`: the log watcher
/// threads record those, and where they fall between the lifecycle events is up to the scheduler.
/// Nor is `backend_scoped`, the host's answer about a systemd scope, a lifecycle event.
pub(super) fn events(supervisor: &Supervisor) -> Vec<(String, String)> {
    let events: serde_json::Value =
        serde_json::from_str(&supervisor.events_json()).expect("the event log is valid JSON");
    let text = |value: &serde_json::Value| value.as_str().unwrap_or("-").to_owned();
    events["events"]
        .as_array()
        .expect("an event list")
        .iter()
        .map(|event| (text(&event["kind"]), text(&event["model"])))
        .filter(|(kind, _)| kind != "startup_marker" && kind != "backend_scoped")
        .collect()
}

/// The launches the fake backends logged so far, oldest first.
pub(super) fn launch_lines(log: &Path) -> Vec<String> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_missing_credential_refuses_the_switch_and_the_old_model_keeps_serving() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let keyring = FakeSecretTool::install(&temp, &[]);
    let mut supervisor = supervisor(&temp, &log);
    supervisor
        .start_requested(request(SERVING), EventKind::Started)
        .unwrap();
    wait_for_launches(&log, 1);
    let serving_pid = supervisor
        .current_pids()
        .0
        .expect("the serving model has a process");

    let error = supervisor
        .switch_selected_model_outcome(request(CREDENTIALED), EventKind::Switched)
        .expect_err("a switch whose credential cannot be read is refused, it does not fall back");

    assert_eq!(error.reply().0, 502, "{error}");
    assert!(error.to_string().contains("`hf-token`"), "{error}");
    assert_serving_untouched(&mut supervisor, &log, serving_pid);
    assert_eq!(keyring.asked_for(), ["hf-token"]);
    supervisor.unload_outcome().unwrap();
}

/// The model that served before is still the primary, in the same process, and nothing else was
/// stopped or started: no fallback, no recovery.
fn assert_serving_untouched(supervisor: &mut Supervisor, log: &Path, serving_pid: Pid) {
    assert_eq!(supervisor.current_pids().0, Some(serving_pid));
    assert!(
        crate::platform::process::group_alive(serving_pid),
        "the model that served was stopped"
    );
    assert_eq!(supervisor.primary.model.as_deref(), Some(SERVING));
    assert!(supervisor.recovery.record().is_none());
    let status: serde_json::Value = serde_json::from_str(&supervisor.status_json()).unwrap();
    assert_ne!(status["last_event"], "fallback_after_failure");
    assert_ne!(status["last_event"], "switch_failed_fallback");
    assert_eq!(
        events(supervisor),
        [("model_started".to_owned(), SERVING.to_owned())],
        "only the model that serves was ever started"
    );
    assert_eq!(launch_lines(log).len(), 1, "{:?}", launch_lines(log));
}

#[test]
fn a_switch_to_a_model_without_credentials_reads_the_keyring_zero_times() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let keyring = FakeSecretTool::install(&temp, &[("hf-token", SECRET)]);
    let mut supervisor = supervisor(&temp, &log);
    supervisor
        .start_requested(request(SERVING), EventKind::Started)
        .unwrap();
    wait_for_launches(&log, 1);

    let outcome = supervisor
        .switch_selected_model_outcome(request(FALLBACK), EventKind::Switched)
        .unwrap();

    assert_eq!(
        outcome,
        SwitchOutcome {
            requested_model: FALLBACK.to_string(),
            active_model: FALLBACK.to_string(),
            fallback_cause: None,
            preflight: None,
            preflight_facts: None,
        }
    );
    wait_for_launches(&log, 2);
    assert!(
        keyring.asked_for().is_empty(),
        "the keyring was read: {:?}",
        keyring.asked_for()
    );
    supervisor.unload_outcome().unwrap();
}

/// A lease resume is a start with nothing to stop, and it reads no keyring: the model that was
/// running kept the secrets of its launch, and the restart reuses them. The reads counted from
/// `read_by_the_start` are the resume's, and there are none. It is the same fact as
/// `kept_secrets::a_lease_restore_restarts_the_model_with_zero_keyring_reads`, measured on a fake
/// `secret-tool` instead of a source the test hands the supervisor, and it keeps the older fact
/// its first name recorded: a resume used to read the keyring itself at the spawn.
#[test]
fn a_lease_resume_reuses_the_secrets_of_the_launch() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let keyring = FakeSecretTool::install(&temp, &[("hf-token", SECRET)]);
    let mut supervisor = supervisor(&temp, &log);
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(2_000), Mib::from(20_000))));
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    supervisor
        .start_requested(request(CREDENTIALED), EventKind::Started)
        .unwrap();
    wait_for_launches(&log, 1);
    // The first start read the keyring once; the resume is what is counted from here.
    let read_by_the_start = keyring.asked_for().len();
    let grant = supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    assert!(supervisor.primary.child.is_none(), "the lease stopped it");
    assert_eq!(
        keyring.asked_for().len(),
        read_by_the_start,
        "taking the GPU reads no credential"
    );
    supervisor.release_gpu_lease(&grant.lease_id);
    assert_eq!(
        keyring.asked_for().len(),
        read_by_the_start,
        "returning the GPU reads no credential until the model is reloaded"
    );

    // The watchdog runs this under the Supervisor lock (`spawn_exit_watchdog_until`).
    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(11));

    assert!(supervisor.primary.child.is_some(), "the lease resumed it");
    wait_for_launches(&log, 2);
    assert!(
        keyring.asked_for()[read_by_the_start..].is_empty(),
        "the restart of the model that was running reads no credential: {:?}",
        keyring.asked_for()
    );
    let launches = launch_lines(&log);
    assert!(
        launches
            .iter()
            .all(|line| line.starts_with("fake resolved ")),
        "every launch of the credentialed model got its secret: {launches:?}"
    );
    assert!(supervisor.events_json().contains("lease_resumed"));
    supervisor.unload_outcome().unwrap();
}

/// A supervisor on a stand-in keyring that stores `hf-token`, with the model that serves already
/// started: `SERVING` takes no credential, so the credential is for the next model.
fn serving_on_a_stand_in(
    temp: &TempDir,
    log: &Path,
    credentialed: &[&str],
    stored: &[(&str, &str)],
) -> (Supervisor, std::sync::Arc<StandInSource>, Pid) {
    let source = StandInSource::storing(stored);
    let mut supervisor = supervisor_with_credentials_on(temp, log, credentialed);
    supervisor.use_keyring(source.keyring());
    supervisor
        .start_requested(request(SERVING), EventKind::Started)
        .unwrap();
    wait_for_launches(log, 1);
    let pid = supervisor
        .current_pids()
        .0
        .expect("the serving model has a process");
    (supervisor, source, pid)
}

#[test]
fn a_missing_credential_refuses_a_fallback_and_the_old_model_keeps_serving() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let (mut supervisor, source, pid) = serving_on_a_stand_in(&temp, &log, &[FALLBACK], &[]);

    let error = supervisor
        .select_fallback_outcome()
        .expect_err("the fallback's credential cannot be read");

    assert!(error.to_string().contains("`hf-token`"), "{error}");
    assert_serving_untouched(&mut supervisor, &log, pid);
    assert_eq!(source.asked_for(), ["hf-token"]);
    supervisor.unload_outcome().unwrap();
}

#[test]
fn a_missing_credential_refuses_a_restart_and_the_old_model_keeps_serving() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let source = StandInSource::storing(&[("hf-token", SECRET)]);
    let mut supervisor = supervisor(&temp, &log);
    supervisor.use_keyring(source.keyring());
    supervisor
        .start_requested(request(CREDENTIALED), EventKind::Started)
        .unwrap();
    wait_for_launches(&log, 1);
    let pid = supervisor.current_pids().0.unwrap();
    // The credential the model started with is gone from the store when it is asked to restart.
    source.forget("hf-token");

    let error = supervisor
        .restart_outcome()
        .expect_err("the credential of the model that restarts cannot be read");

    assert!(error.to_string().contains("`hf-token`"), "{error}");
    assert_eq!(supervisor.current_pids().0, Some(pid));
    assert!(crate::platform::process::group_alive(pid));
    assert_eq!(launch_lines(&log).len(), 1, "no model was started again");
    assert!(supervisor.recovery.record().is_none());
    assert_eq!(source.asked_for(), ["hf-token", "hf-token"]);
    supervisor.unload_outcome().unwrap();
}

#[test]
fn a_missing_credential_refuses_a_mode_change_and_the_old_model_keeps_serving() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let source = StandInSource::storing(&[("hf-token", SECRET)]);
    let mut supervisor = supervisor_with_credentials_on(&temp, &log, &[FALLBACK]);
    supervisor.use_keyring(source.keyring());
    // A model that takes runtime modes, started with its credential.
    supervisor
        .start_requested(request(FALLBACK), EventKind::Started)
        .unwrap();
    wait_for_launches(&log, 1);
    let pid = supervisor.current_pids().0.unwrap();
    source.forget("hf-token");

    let error = supervisor
        .set_mode(crate::testkit::mode_launch_from_body(r#"{"mode":"coding"}"#).unwrap())
        .expect_err("the credential of the model that restarts under the mode cannot be read");

    assert!(
        // The read that refused is the one under the lifecycle lock, before the stop of the model
        // that serves: the class that says the step started nothing (M-3). The words, the control
        // category and the 502 are the `Credential` refusal's, unchanged.
        matches!(&error, SupervisorError::CredentialBeforeStop(_)),
        "{error:?}"
    );
    assert!(error.to_string().contains("`hf-token`"), "{error}");
    assert_eq!(supervisor.current_pids().0, Some(pid));
    assert!(crate::platform::process::group_alive(pid));
    assert_eq!(launch_lines(&log).len(), 1);
    assert_eq!(supervisor.current_mode, None, "the mode did not change");
    supervisor.unload_outcome().unwrap();
}

#[test]
fn stop_still_stops_on_purpose() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    // `/stop` brings the fallback up in place of the model it stops. The fallback's credential is
    // missing: the model stops anyway, and the error says why nothing came up.
    let (mut supervisor, source, pid) = serving_on_a_stand_in(&temp, &log, &[FALLBACK], &[]);

    let error = supervisor
        .stop_to_fallback_outcome()
        .expect_err("the fallback cannot start without its credential");

    assert!(error.to_string().contains("`hf-token`"), "{error}");
    wait_until("the model that served to be stopped", PATIENCE, || {
        !crate::platform::process::group_alive(pid)
    });
    assert!(!supervisor.primary.is_running(), "nothing runs after /stop");
    assert_eq!(
        events(&supervisor)
            .iter()
            .filter(|(kind, _)| kind == "model_started")
            .count(),
        1,
        "the fallback was never started"
    );
    assert_eq!(launch_lines(&log).len(), 1);
    assert_eq!(source.asked_for(), ["hf-token"]);
}
