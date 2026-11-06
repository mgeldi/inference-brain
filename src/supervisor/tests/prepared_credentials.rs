//! Credentials a worker route read before the Supervisor lock, and what the locked switch does
//! with them: it uses them when they are the secrets of the credentials its command names, else
//! it reads again, still before the old model stops. A start that begins after the old model is
//! gone (the fallback after a failed spawn) reads under the lock, when it spawns.
//!
//! The keyring is a `StandInSource` handed to the supervisor, so a read can be placed in time: its
//! hook records whether the model that served was still running when each credential was read.

use super::credential_order::{
    CREDENTIALED, FALLBACK, SECRET, SERVING, catalog, events, launch_lines, request,
};
use super::*;
use crate::credentials::SecretEnv;
use crate::launch::plan::LaunchPlan;
use crate::testkit::credentials::StandInSource;
use std::sync::atomic::{AtomicU32, Ordering};

/// A stand-in keyring that stores `hf-token` and `other`, and notes at each read whether the
/// process `serving` (set once the model has started) is still running.
struct Watched {
    source: Arc<StandInSource>,
    serving: Arc<AtomicU32>,
    old_model_alive_at_read: Arc<Mutex<Vec<bool>>>,
}

impl Watched {
    fn new() -> Self {
        let serving = Arc::new(AtomicU32::new(0));
        let alive = Arc::new(Mutex::new(Vec::new()));
        let source = StandInSource::storing_and_watching(
            &[("hf-token", SECRET), ("other", "other-secret-value")],
            {
                let (serving, alive) = (Arc::clone(&serving), Arc::clone(&alive));
                move |_| {
                    let pid = serving.load(Ordering::SeqCst);
                    alive
                        .lock_recover()
                        .push(crate::platform::process::group_alive(Pid::from(pid)));
                }
            },
        );
        Self {
            source,
            serving,
            old_model_alive_at_read: alive,
        }
    }

    fn alive_at_read(&self) -> Vec<bool> {
        self.old_model_alive_at_read.lock_recover().clone()
    }
}

/// `SERVING` is started on `supervisor`, and the watcher told which process it is.
fn serve(supervisor: &mut Supervisor, log: &Path, watched: &Watched) -> Pid {
    supervisor
        .start_requested(request(SERVING), EventKind::Started)
        .unwrap();
    wait_for_launches(log, 1);
    let pid = supervisor.current_pids().0.expect("a serving process");
    watched.serving.store(pid.get(), Ordering::SeqCst);
    pid
}

fn rig(temp: &TempDir, credentialed: &[&str]) -> (Supervisor, PathBuf, Watched) {
    let log = temp.join("launches.log");
    let watched = Watched::new();
    let mut supervisor =
        Supervisor::with_terminal_output(catalog(temp, &log, credentialed), None, false);
    supervisor.use_keyring(watched.source.keyring());
    (supervisor, log, watched)
}

#[test]
fn the_secret_is_read_once_per_switch() {
    let temp = TempDir::new("supervisor");
    let (mut supervisor, log, watched) = rig(&temp, &[CREDENTIALED]);
    serve(&mut supervisor, &log, &watched);

    // The worker route reads with no lock, then the locked switch starts the model.
    let credentials = supervisor
        .launch_inputs()
        .credentials_for(&request(CREDENTIALED))
        .unwrap();
    let outcome = supervisor
        .switch_outcome_with(request(CREDENTIALED), credentials, EventKind::Switched)
        .unwrap();

    assert_eq!(outcome.active_model, CREDENTIALED);
    assert_eq!(outcome.fallback_cause, None);
    wait_for_launches(&log, 2);
    assert_eq!(watched.source.asked_for(), ["hf-token"]);
    assert_eq!(
        watched.alive_at_read(),
        [true],
        "the credential was read while the old model still served"
    );
    assert_eq!(
        launch_lines(&log)[1].split_whitespace().nth(1),
        Some("resolved"),
        "the backend got the secret that was read ahead"
    );
    supervisor.unload_outcome().unwrap();
}

#[test]
fn a_secret_read_for_other_env_names_is_discarded_and_resolved_again() {
    let temp = TempDir::new("supervisor");
    let (mut supervisor, log, watched) = rig(&temp, &[CREDENTIALED]);
    serve(&mut supervisor, &log, &watched);
    let other = SecretEnv::resolve(
        &[("OTHER_TOKEN".to_owned(), "@credential:other".to_owned())],
        &*watched.source,
    )
    .unwrap();
    let (plan, _) = supervisor
        .plan_for(&request(CREDENTIALED), Credentials::BeforeStop)
        .unwrap();

    let outcome = supervisor
        .switch_prepared(
            &plan,
            Some(other),
            LaunchAsk::new("balanced".into(), None, EventKind::Switched),
        )
        .unwrap();

    assert_eq!(outcome.active_model, CREDENTIALED);
    assert_eq!(watched.source.asked_for(), ["other", "hf-token"]);
    assert_eq!(
        watched.alive_at_read(),
        [true, true],
        "the second read happened before the old model stopped"
    );
    wait_for_launches(&log, 2);
    assert_eq!(
        launch_lines(&log)[1].split_whitespace().nth(1),
        Some("resolved"),
        "the backend got the secret of its own credential"
    );
    supervisor.unload_outcome().unwrap();
}

#[test]
fn a_catalog_reload_after_the_read_discards_it() {
    let temp = TempDir::new("supervisor");
    let (mut supervisor, log, watched) = rig(&temp, &[CREDENTIALED]);
    serve(&mut supervisor, &log, &watched);
    let credentials = supervisor
        .launch_inputs()
        .credentials_for(&request(CREDENTIALED))
        .unwrap();
    // The catalog the secrets were read for is not the one the locked switch holds.
    let config = supervisor.config_snapshot();
    supervisor.replace_config(config).unwrap();

    supervisor
        .switch_outcome_with(request(CREDENTIALED), credentials, EventKind::Switched)
        .unwrap();

    assert_eq!(watched.source.asked_for(), ["hf-token", "hf-token"]);
    supervisor.unload_outcome().unwrap();
}

#[test]
fn a_request_that_cannot_start_reads_nothing_ahead_and_the_locked_switch_says_why() {
    let temp = TempDir::new("supervisor");
    let (mut supervisor, log, watched) = rig(&temp, &[CREDENTIALED]);
    let pid = serve(&mut supervisor, &log, &watched);

    let credentials = supervisor
        .launch_inputs()
        .credentials_for(&request("no-such-model"))
        .unwrap();
    assert!(matches!(credentials, Credentials::BeforeStop));
    let error = supervisor
        .switch_outcome_with(request("no-such-model"), credentials, EventKind::Switched)
        .unwrap_err();

    assert_eq!(error.reply().0, 400, "{error}");
    assert!(watched.source.asked_for().is_empty());
    assert_eq!(supervisor.current_pids().0, Some(pid));
    supervisor.unload_outcome().unwrap();
}

#[test]
fn the_fallback_after_a_failed_spawn_resolves_under_the_lock() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let watched = Watched::new();
    let mut config = catalog(&temp, &log, &[FALLBACK]);
    // A model that passes every check and then cannot be exec'd, so the switch fails after the
    // old model is gone.
    let unspawnable = temp.join("unspawnable-backend");
    write_fake_server(&unspawnable, "#!/no-such-interpreter-for-inference-test\n");
    set_model_backend_program(&mut config, "quantized-test", unspawnable);
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.use_keyring(watched.source.keyring());
    let serving_pid = serve(&mut supervisor, &log, &watched);

    let outcome = supervisor
        .switch_outcome(request("quantized-test"), EventKind::Switched)
        .unwrap();

    assert_eq!(outcome.active_model, FALLBACK);
    assert!(outcome.fallback_cause.as_deref().unwrap().contains("spawn"));
    assert_eq!(
        watched.source.asked_for(),
        ["hf-token"],
        "the switched-to model has no credential; the fallback's is read once"
    );
    assert_eq!(
        watched.alive_at_read(),
        [false],
        "the fallback reads at its own spawn, after the old model is gone"
    );
    assert!(!crate::platform::process::group_alive(serving_pid));
    wait_for_launches(&log, 2);
    assert_eq!(
        launch_lines(&log)[1].split_whitespace().nth(1),
        Some("resolved")
    );
    supervisor.unload_outcome().unwrap();
}

#[test]
fn no_event_or_error_text_contains_the_secret() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let watched = Watched::new();
    let mut config = catalog(&temp, &log, &[CREDENTIALED]);
    // The credentialed model cannot be exec'd either: its secret has been read, and the failure
    // that follows is reported in an error, an event and the status.
    let unspawnable = temp.join("unspawnable-backend");
    write_fake_server(&unspawnable, "#!/no-such-interpreter-for-inference-test\n");
    set_model_backend_program(&mut config, CREDENTIALED, unspawnable);
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.use_keyring(watched.source.keyring());
    serve(&mut supervisor, &log, &watched);
    let credentials = supervisor
        .launch_inputs()
        .credentials_for(&request(CREDENTIALED))
        .unwrap();

    let outcome = supervisor
        .switch_outcome_with(request(CREDENTIALED), credentials, EventKind::Switched)
        .unwrap();

    assert_eq!(outcome.active_model, FALLBACK, "the spawn failed");
    assert_eq!(watched.source.asked_for(), ["hf-token"]);
    let texts = [
        format!("{outcome:?}"),
        supervisor.events_json(),
        supervisor.status_json(),
        supervisor.runtime_json("[]", None),
        format!("{:?}", events(&supervisor)),
    ];
    for text in texts {
        assert!(!text.contains(SECRET), "the secret is in {text}");
    }
    supervisor.unload_outcome().unwrap();
}

#[test]
fn a_plan_never_holds_the_secret() {
    let temp = TempDir::new("supervisor");
    let (supervisor, _log, watched) = rig(&temp, &[CREDENTIALED]);
    let (plan, _) = supervisor
        .plan_for(&request(CREDENTIALED), Credentials::BeforeStop)
        .unwrap();

    let secrets = plan.materialize(&*watched.source).unwrap();

    assert_eq!(plan.facts().credentials, ["hf-token"]);
    let described = format!("{plan:?} {secrets:?}");
    assert!(described.contains("@credential:hf-token"), "{described}");
    assert!(!described.contains(SECRET), "{described}");
    assert_plan_keeps_marker(&plan);
}

fn assert_plan_keeps_marker(plan: &LaunchPlan) {
    for command in [plan.built(), plan.command()] {
        assert!(
            command
                .env
                .iter()
                .any(|(_, value)| value == "@credential:hf-token"),
            "{command:?}"
        );
    }
}

#[test]
fn secrets_read_for_one_request_are_not_used_for_another() {
    let temp = TempDir::new("supervisor");
    // Both models take `HF_TOKEN=@credential:hf-token`: the names are the same, the request is not.
    let (mut supervisor, log, watched) = rig(&temp, &[CREDENTIALED, FALLBACK]);
    serve(&mut supervisor, &log, &watched);
    let credentials = supervisor
        .launch_inputs()
        .credentials_for(&request(CREDENTIALED))
        .unwrap();

    let outcome = supervisor
        .switch_outcome_with(request(FALLBACK), credentials, EventKind::Switched)
        .unwrap();

    assert_eq!(outcome.active_model, FALLBACK);
    assert_eq!(
        watched.source.asked_for(),
        ["hf-token", "hf-token"],
        "what was read for the other request is dropped and read again"
    );
    assert_eq!(watched.alive_at_read(), [true, true]);
    supervisor.unload_outcome().unwrap();
}

#[test]
fn a_prepared_plan_whose_weights_are_gone_is_refused_and_the_old_model_keeps_serving() {
    let temp = TempDir::new("supervisor");
    let (mut supervisor, log, watched) = rig(&temp, &[CREDENTIALED]);
    let pid = serve(&mut supervisor, &log, &watched);
    let credentials = supervisor
        .launch_inputs()
        .credentials_for(&request(CREDENTIALED))
        .unwrap();
    // The weights go between the worker's read and the locked switch.
    let weights = supervisor.config.model(CREDENTIALED).unwrap().file.clone();
    fs::remove_file(supervisor.config.settings.model_dir.join(weights)).unwrap();

    let error = supervisor
        .switch_outcome_with(request(CREDENTIALED), credentials, EventKind::Switched)
        .unwrap_err();

    assert_eq!(error.reply().0, 400, "{error}");
    assert_eq!(supervisor.current_pids().0, Some(pid));
    assert!(crate::platform::process::group_alive(pid));
    assert_eq!(watched.source.asked_for(), ["hf-token"], "no second read");
    assert_eq!(launch_lines(&log).len(), 1);
    supervisor.unload_outcome().unwrap();
}

#[test]
fn a_busy_port_refuses_the_switch_before_the_keyring_is_read() {
    let temp = TempDir::new("supervisor");
    let (mut supervisor, log, watched) = rig(&temp, &[CREDENTIALED]);
    let pid = serve(&mut supervisor, &log, &watched);
    let port = unused_loopback_port();
    let _holder = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let busy = LaunchRequest {
        port: Some(Port::from(port)),
        ..request(CREDENTIALED)
    };

    let error = supervisor
        .switch_outcome(busy, EventKind::Switched)
        .unwrap_err();

    assert_eq!(error.reply().0, 409, "{error}");
    assert!(
        error.to_string().contains(&format!("127.0.0.1:{port}")),
        "{error}"
    );
    assert!(
        watched.source.asked_for().is_empty(),
        "the keyring was read for a launch whose port is taken: {:?}",
        watched.source.asked_for()
    );
    assert_eq!(supervisor.current_pids().0, Some(pid));
    supervisor.unload_outcome().unwrap();
}

#[test]
fn a_refused_credential_leaves_the_gateway_where_it_was() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("launches.log");
    let mut config = catalog(&temp, &log, &[CREDENTIALED]);
    // Both kept on the pool, as claimed pairs: `serving_public` goes into the config the launch
    // binds and into the backend child's command line, and `other_public` is the port of the
    // model the switch moves to, which the gateway of that launch binds. Neither is a port this
    // test can bind at the ask.
    let serving_public = crate::test_ports::reserve_gateway_port_claimed(true);
    let other_public = crate::test_ports::reserve_gateway_port_claimed(true);
    config.settings.default_port = Port::from(serving_public);
    // At each read: is the public port of the model being switched to already listening?
    let listening_at_read = Arc::new(Mutex::new(Vec::new()));
    let source = StandInSource::storing_and_watching(&[], {
        let listening_at_read = Arc::clone(&listening_at_read);
        move |_| {
            let listening = std::net::TcpStream::connect(("127.0.0.1", other_public)).is_ok();
            listening_at_read.lock_recover().push(listening);
        }
    });
    let mut supervisor = Supervisor::new(config, None);
    supervisor.use_keyring(source.keyring());
    let owner = Arc::new(Mutex::new(supervisor));
    let admission = owner.lock_recover().sleep.admission();
    let events = owner.lock_recover().event_log();
    let gateway = crate::inference_gateway::GatewayPorts::new(&owner, events, admission).unwrap();
    owner
        .lock_recover()
        .configure_gateway(
            gateway,
            &crate::hibernation_policy::HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    let mut supervisor = owner.lock_recover();
    let serving = LaunchRequest {
        port: Some(Port::from(serving_public)),
        ..request(SERVING)
    };
    supervisor
        .start_requested(serving, EventKind::Started)
        .unwrap();
    wait_for_launches(&log, 1);
    let moved = LaunchRequest {
        port: Some(Port::from(other_public)),
        ..request(CREDENTIALED)
    };

    let error = supervisor
        .switch_outcome(moved, EventKind::Switched)
        .unwrap_err();

    assert!(error.to_string().contains("`hf-token`"), "{error}");
    assert_eq!(*listening_at_read.lock_recover(), [false]);
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", other_public)).is_err(),
        "the refused switch left a listener on the public port of the model it refused"
    );
    supervisor.shutdown();
}
