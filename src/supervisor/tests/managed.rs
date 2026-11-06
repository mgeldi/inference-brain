//! `ManagedModel`: the process a supervisor owns for one model and everything it knows about
//! it, kept twice (the primary and the approval sidecar) without either seeing the other.

use super::super::managed::{ManagedModel, StartedModel};
use super::credential_order::SECRET;
use super::*;
use crate::backends::builds::EngineBuilds;
use crate::credentials::SecretEnv;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::readiness::spawn_log_readiness_watcher;
use crate::telemetry::EventLog;
use crate::testkit::credentials::StandInSource;

fn request(model: &str) -> LaunchRequest {
    LaunchRequest {
        model: model.to_string(),
        preset: "balanced".to_string(),
        port: Some(Port::from(0)),
        extra_args: Vec::new(),
    }
}

/// A `StartedModel` for `model` around a real, sleeping process, with every field set.
fn started(config: &Config, model: &str, port: u16) -> StartedModel {
    let launch = build_command(config, &request(model)).unwrap();
    let startup = Arc::new(Mutex::new(StartupProgress::new_for_backend(launch.backend)));
    let readiness = spawn_log_readiness_watcher(
        Duration::from_secs(60),
        model.to_string(),
        Arc::clone(&startup),
        Arc::new(Mutex::new(EventLog::new(10))),
    );
    StartedModel {
        child: Command::new("sleep").arg("20").spawn().unwrap(),
        model: model.to_string(),
        backend_port: Port::from(port),
        backend: launch.backend,
        label: launch.backend_label.clone(),
        launch,
        secrets: SecretEnv::default(),
        startup,
        readiness: Some(readiness),
        started_at: Instant::now(),
    }
}

/// Everything `managed` holds that stays put while the model runs (the startup progress moves
/// with the log, so only whether there is one), as text to compare.
fn snapshot(managed: &ManagedModel) -> String {
    format!(
        "pid={:?} model={:?} port={:?} backend={:?} label={:?} launch={:?} startup={} \
             readiness={} started_at={:?}",
        managed.child.as_ref().map(Child::id),
        managed.model,
        managed.backend_port,
        managed.backend,
        managed.label,
        managed.launch,
        managed.startup.is_some(),
        managed.readiness.is_some(),
        managed.started_at,
    )
}

fn kill(mut child: Child) {
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn managed_model_clear_resets_every_field() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut managed = ManagedModel::default();
    let started = started(&config, "dense-test", 8080);
    let plan = LaunchPlan::from_built(
        &config,
        &EngineBuilds::static_only(),
        started.launch.clone(),
        LaunchRole::Primary,
    );
    managed.install_launched(started, plan);
    // Naming every field makes a field added later fail to compile here until it is checked.
    let ManagedModel {
        child,
        model,
        backend_port,
        backend,
        label,
        launch,
        plan,
        secrets,
        parked,
        startup,
        readiness,
        started_at,
    } = &managed;
    assert!(child.is_some() && model.is_some() && backend_port.is_some() && backend.is_some());
    assert!(label.is_some() && launch.is_some() && startup.is_some() && readiness.is_some());
    assert!(started_at.is_some() && plan.is_some() && secrets.is_some());
    assert!(
        parked.is_none(),
        "an install keeps the secrets of its own launch, it parks nothing"
    );

    let child = managed.clear();

    let ManagedModel {
        child: cleared_child,
        model,
        backend_port,
        backend,
        label,
        launch,
        plan,
        secrets,
        parked,
        startup,
        readiness,
        started_at,
    } = &managed;
    assert!(
        cleared_child.is_none() && model.is_none() && backend_port.is_none() && backend.is_none()
    );
    assert!(label.is_none() && launch.is_none() && startup.is_none() && readiness.is_none());
    assert!(started_at.is_none() && plan.is_none() && secrets.is_none() && parked.is_none());
    assert!(!managed.is_running());
    kill(child.expect("clear hands the child back"));
}

#[test]
fn install_then_clear_round_trips() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut managed = ManagedModel::default();
    assert!(!managed.is_running());
    assert!(managed.clear().is_none(), "nothing to hand back yet");

    let first = started(&config, "dense-test", 8080);
    let (first_pid, first_launch) = (first.child.id(), first.launch.clone());
    managed.install(first);
    assert!(managed.is_running());
    assert_eq!(managed.child.as_ref().map(Child::id), Some(first_pid));
    assert_eq!(managed.model.as_deref(), Some("dense-test"));
    assert_eq!(managed.backend_port, Some(Port::from(8080)));
    assert_eq!(managed.backend, Some(first_launch.backend));
    assert_eq!(
        managed.label.as_deref(),
        Some(first_launch.backend_label.as_str())
    );
    assert_eq!(managed.launch, Some(first_launch));

    let cleared = managed.clear().expect("the child is handed back");
    assert_eq!(cleared.id(), first_pid);
    assert!(!managed.is_running());
    kill(cleared);

    // The cleared slot takes the next model with none of the first left over.
    let second = started(&config, "moe-test", 8081);
    let second_pid = second.child.id();
    managed.install(second);
    assert_eq!(managed.child.as_ref().map(Child::id), Some(second_pid));
    assert_eq!(managed.model.as_deref(), Some("moe-test"));
    assert_eq!(managed.backend_port, Some(Port::from(8081)));
    assert_eq!(
        managed
            .launch
            .as_ref()
            .map(|launch| launch.model_key.as_str()),
        Some("moe-test")
    );
    kill(managed.clear().unwrap());
}

/// The environment of a launch whose `HF_TOKEN` is the `@credential:` marker for `credential`, the
/// way a catalog model's `env` names one.
fn marker_env(credential: &str) -> Vec<(String, String)> {
    vec![(
        "HF_TOKEN".to_string(),
        format!("@credential:{credential}", credential = credential),
    )]
}

/// The secrets resolved for the marker of `credential`: what the launch of a model with that `env`
/// keeps. No test here prints a value: `SecretEnv`'s `Debug` prints the variable names.
fn secrets_for(credential: &str) -> SecretEnv {
    let source = StandInSource::storing(&[(credential, SECRET)]);
    SecretEnv::resolve(&marker_env(credential), &*source)
        .expect("the credential of a stored pair resolves")
}

/// A slot holding a launch of `model` that kept the secrets of the marker for `credential`, with
/// the environment that launch was read for.
fn installed_with(
    config: &Config,
    model: &str,
    credential: &str,
) -> (ManagedModel, Vec<(String, String)>) {
    let mut started = started(config, model, 8080);
    started.secrets = secrets_for(credential);
    let mut managed = ManagedModel::default();
    managed.install(started);
    (managed, marker_env(credential))
}

/// What a start of `model` takes from this slot: the secrets its launch kept, and only when they
/// name that model and cover the credentials `env` of the start. This is the guard
/// `Supervisor::launch_secrets` applies (`KeptSecrets::into_secrets_for`): the value leaves the
/// slot whatever the answer, so what a refused start took is dropped.
fn take_secrets(
    managed: &mut ManagedModel,
    model: &str,
    env: &[(String, String)],
) -> Option<SecretEnv> {
    managed.take_kept()?.into_secrets_for(model, env)
}

#[test]
fn the_restart_of_the_same_model_with_the_same_markers_reuses_them() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let (mut managed, env) = installed_with(&config, "moe-test", "hf-token");

    let reused = take_secrets(&mut managed, "moe-test", &env)
        .expect("the launch of the model the secrets were read for reuses them");
    assert!(
        reused.covers(&env),
        "what the restart got is not the secret of the markers it names"
    );
    assert!(
        take_secrets(&mut managed, "moe-test", &env).is_none(),
        "the slot answered twice"
    );
    kill(managed.clear().expect("the installed model has a process"));
}

#[test]
fn the_secrets_of_one_model_are_not_given_to_the_start_of_another() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    // The other model's launch names the very same marker, so only the model they were read for
    // tells these secrets from its own.
    let (mut managed, env) = installed_with(&config, "moe-test", "hf-token");

    assert!(
        take_secrets(&mut managed, "dense-test", &env).is_none(),
        "a launch of another model took the secrets kept for moe-test"
    );
    assert!(
        take_secrets(&mut managed, "moe-test", &env).is_none(),
        "the slot kept a secret after it refused a start of another model"
    );
    kill(managed.clear().expect("the installed model has a process"));
}

#[test]
fn kept_secrets_that_do_not_cover_the_new_launch_are_not_used() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    // The model is its own, but the launch names another credential ...
    let (mut managed, env) = installed_with(&config, "moe-test", "hf-token");
    assert!(
        take_secrets(&mut managed, "moe-test", &marker_env("other-token")).is_none(),
        "the kept secret of `hf-token` started a launch that names `other-token`"
    );
    assert!(
        take_secrets(&mut managed, "moe-test", &env).is_none(),
        "the slot kept a secret after it refused a launch it does not cover"
    );
    kill(
        managed
            .clear()
            .expect("the model of the first refusal has a process"),
    );

    // ... and the case of one marker more than the kept secrets ever resolved.
    let (mut managed, mut env) = installed_with(&config, "moe-test", "hf-token");
    env.push(("API_KEY".to_string(), "@credential:api-key".to_string()));
    assert!(
        take_secrets(&mut managed, "moe-test", &env).is_none(),
        "the kept secrets of one marker were used for a launch of two"
    );
    kill(
        managed
            .clear()
            .expect("the model of the second refusal has a process"),
    );
}

/// A supervisor with a primary running and the approval sidecar next to it.
fn supervisor_with_sidecar(temp: &TempDir) -> Supervisor {
    let log = temp.join("fake.log");
    let mut config = config_with_fake_server(temp, &ready_script(&log));
    config.settings.approval_model = Some("dense-test".to_string());
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor
        .switch(request("moe-test"), EventKind::Started)
        .unwrap();
    supervisor
        .start_approval_sidecar(EventKind::Switched)
        .unwrap();
    wait_for_launches(&log, 2);
    supervisor
}

#[test]
fn primary_and_approval_do_not_alias() {
    let temp = TempDir::new("supervisor");
    let mut supervisor = supervisor_with_sidecar(&temp);
    let (primary_before, approval_before) = (
        snapshot(&supervisor.primary),
        snapshot(&supervisor.approval),
    );
    assert_ne!(primary_before, approval_before);

    // Replacing the primary leaves the approval byte-identical ...
    supervisor
        .switch(request("quantized-test"), EventKind::Switched)
        .unwrap();
    assert_ne!(snapshot(&supervisor.primary), primary_before);
    assert_eq!(snapshot(&supervisor.approval), approval_before);

    // ... and stopping the approval leaves the primary so.
    let primary_after = snapshot(&supervisor.primary);
    supervisor.stop_approval_child().unwrap();
    assert_ne!(snapshot(&supervisor.approval), approval_before);
    assert_eq!(snapshot(&supervisor.primary), primary_after);
}

#[test]
fn stop_primary_leaves_the_approval_sidecar_running() {
    let temp = TempDir::new("supervisor");
    let mut supervisor = supervisor_with_sidecar(&temp);
    let (primary, sidecar) = supervisor.current_pids();
    let (primary, sidecar) = (primary.unwrap(), sidecar.unwrap());

    supervisor.stop_child().unwrap();

    assert!(!supervisor.primary.is_running());
    assert!(supervisor.approval.is_running());
    assert_eq!(supervisor.current_pids(), (None, Some(sidecar)));
    assert!(!process_is_alive(primary.get()));
    assert!(process_is_alive(sidecar.get()));
    assert_eq!(supervisor.approval.model.as_deref(), Some("dense-test"));
    let status = serde_json::from_str::<serde_json::Value>(&supervisor.status_json()).unwrap();
    assert_eq!(status["approval"]["state"], "running");
    assert_eq!(status["state"], "stopped");
}
